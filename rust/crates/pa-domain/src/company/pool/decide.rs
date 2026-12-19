//! The decisions of [`SessionPool`]: allocation, parking, archiving and the slot exchange.

use super::{
    AllocationDecision, AllocationDecisionMint, ArchiveDecision, ArchiveRefusal, BTreeSet,
    CompanyError, CompanySession, CompanySessionStatus, Ordering, ParkDecision, ParkRefusal,
    PoolQueueCode, Question, QuestionStatus, SessionPool, SessionRequest, archivable, parkable,
    parse_iso_millis, reusable, session_holds_runner,
};

/// `Date.parse(left) - Date.parse(right)` as a sort comparator: NaN compares equal, as a NaN
/// result does in `Array.prototype.sort`.
fn by_age(left: &CompanySession, right: &CompanySession) -> Option<Ordering> {
    let left = parse_iso_millis(&left.last_used_at)?;
    let right = parse_iso_millis(&right.last_used_at)?;
    Some(left.cmp(&right))
}

fn has_pending_question(session_id: &str, questions: &[Question]) -> bool {
    questions.iter().any(|question| {
        question.session_id == session_id && question.status == QuestionStatus::Pending
    })
}

impl SessionPool {
    /// Decide how a request runs: reuse an existing session, mint a new one (and say which parked
    /// sessions must be archived first), or queue with the exact blockers. Never starts a process
    /// and never mutates a record.
    #[must_use]
    pub fn plan(&self, request: &SessionRequest) -> AllocationDecision {
        if let Some(session) = self.select_reusable(request) {
            return reuse(session);
        }
        // The runner limit is checked FIRST: freeing a retained slot for work that still cannot
        // start would trade a live session for nothing.
        let needs_runner = request.require_live_runner.unwrap_or(true);
        if needs_runner && self.live_count() >= self.limits.max_live_runners {
            return AllocationDecision::Queue {
                code: PoolQueueCode::LiveLimit,
                detail: format!(
                    "All {} live runners are in use. Park an idle role to start new work.",
                    self.limits.max_live_runners
                ),
                blocked_by: self.blockers(session_holds_runner),
            };
        }
        let mint = mint_for(request, needs_runner);
        let retained = self.retained_sessions().count();
        if retained < self.limits.max_retained_sessions {
            return AllocationDecision::Allocate {
                archive_candidates: Vec::new(),
                run_epoch: 1,
                reason: format!(
                    "Retained {}/{}; new session for workstream {}.",
                    retained + 1,
                    self.limits.max_retained_sessions,
                    request.workstream_id
                ),
                mint,
            };
        }
        self.plan_under_pressure(request, mint)
    }

    /// The retained bound is reached: archive the oldest parked session, or queue `pool_full`.
    fn plan_under_pressure(
        &self,
        request: &SessionRequest,
        mint: AllocationDecisionMint,
    ) -> AllocationDecision {
        let mut pinned = self.pinned.clone();
        pinned.extend(request.pinned_session_ids.iter().cloned());
        let candidates = self.archive_candidates(&pinned);
        let Some(oldest) = candidates.first() else {
            return AllocationDecision::Queue {
                code: PoolQueueCode::PoolFull,
                detail: format!(
                    "Cả {} phiên đang giữ đều đang bận, đang chờ phản hồi, hoặc đã được ghim. \
                     Hãy giải phóng hoặc lưu trữ một phiên để chạy công việc mới.",
                    self.limits.max_retained_sessions
                ),
                blocked_by: self.blockers(|_| true),
            };
        };
        AllocationDecision::Allocate {
            reason: format!(
                "Archive {} (parked, no task, no pending question) to free a retained slot.",
                oldest.code
            ),
            archive_candidates: candidates,
            run_epoch: 1,
            mint,
        }
    }

    /// May this session park now? Parking disposes its process, so anything that still owes the
    /// user something keeps its runner.
    #[must_use]
    pub fn plan_park(
        &self,
        session_id: &str,
        questions: &[Question],
        attached_terminal_session_ids: &[String],
        now_ms: i64,
    ) -> ParkDecision {
        let Some(session) = self.get(session_id) else {
            return ParkDecision::Refuse(ParkRefusal::UnknownSession);
        };
        let refusal = if !parkable(session) {
            ParkRefusal::StatusNotParkable
        } else if session.active_task_id.is_some() {
            ParkRefusal::HasActiveTask
        } else if has_pending_question(session_id, questions) {
            ParkRefusal::PendingQuestion
        } else if attached_terminal_session_ids
            .iter()
            .any(|id| id == session_id)
        {
            ParkRefusal::TerminalAttached
        } else if !self.idle_long_enough(session, now_ms) {
            ParkRefusal::NotIdleLongEnough
        } else {
            return ParkDecision::Park;
        };
        ParkDecision::Refuse(refusal)
    }

    /// May this session be archived? A session with a live process, an active task, a pin or a
    /// pending question never is, and the caller must have stored the handoff first.
    #[must_use]
    pub fn plan_archive(
        &self,
        session_id: &str,
        questions: &[Question],
        handoff_stored: bool,
    ) -> ArchiveDecision {
        let Some(session) = self.get(session_id) else {
            return ArchiveDecision::Refuse(ArchiveRefusal::UnknownSession);
        };
        let refusal = if !archivable(session) {
            ArchiveRefusal::NotParked
        } else if session.active_task_id.is_some() {
            ArchiveRefusal::HasActiveTask
        } else if self.is_pinned(session_id) {
            ArchiveRefusal::Pinned
        } else if has_pending_question(session_id, questions) {
            ArchiveRefusal::PendingQuestion
        } else if !handoff_stored {
            ArchiveRefusal::HandoffNotStored
        } else {
            return ArchiveDecision::Archive;
        };
        ArchiveDecision::Refuse(refusal)
    }

    /// Parked sessions that may be archived right now, oldest first (ties by code). As in Node,
    /// pending questions are not consulted here; [`Self::plan_archive`] checks them per session.
    #[must_use]
    pub fn archive_candidates(&self, pinned: &BTreeSet<String>) -> Vec<CompanySession> {
        let mut candidates: Vec<CompanySession> = self
            .sessions
            .iter()
            .filter(|session| {
                archivable(session)
                    && !pinned.contains(&session.id)
                    && session.active_task_id.is_none()
            })
            .cloned()
            .collect();
        candidates.sort_by(|left, right| match by_age(left, right) {
            Some(Ordering::Equal) => left.code.cmp(&right.code),
            Some(order) => order,
            None => Ordering::Equal,
        });
        candidates
    }

    /// Idle sessions past the park threshold, oldest first. The caller decides which to park.
    #[must_use]
    pub fn park_candidates(
        &self,
        questions: &[Question],
        attached_terminal_session_ids: &[String],
        now_ms: i64,
    ) -> Vec<CompanySession> {
        let mut candidates: Vec<CompanySession> = self
            .sessions
            .iter()
            .filter(|session| {
                parkable(session)
                    && session.active_task_id.is_none()
                    && !has_pending_question(&session.id, questions)
                    && !attached_terminal_session_ids.contains(&session.id)
                    && self.idle_long_enough(session, now_ms)
            })
            .cloned()
            .collect();
        candidates.sort_by(|left, right| by_age(left, right).unwrap_or(Ordering::Equal));
        candidates
    }

    /// Swap a parked session out for an archived one: the archived session takes the retained
    /// slot and the parked one is released. Ids (and positions) survive the exchange.
    ///
    /// # Errors
    /// `company_session_unknown`, `company_session_not_archived` or
    /// `company_session_not_parked`, as Node; nothing changes then.
    pub fn exchange_slots(
        &mut self,
        archived_session_id: &str,
        parked_session_id: &str,
    ) -> Result<(), CompanyError> {
        let (Some(archived), Some(parked)) =
            (self.get(archived_session_id), self.get(parked_session_id))
        else {
            return Err(CompanyError::new(
                "company_session_unknown",
                format!(
                    "Cannot exchange {archived_session_id} with {parked_session_id}: one of them is unknown."
                ),
            ));
        };
        if archived.status != CompanySessionStatus::Archived {
            return Err(CompanyError::new(
                "company_session_not_archived",
                format!(
                    "{} is {}, not archived.",
                    archived.code,
                    status_name(archived.status)
                ),
            ));
        }
        if !archivable(parked) {
            return Err(CompanyError::new(
                "company_session_not_parked",
                format!(
                    "{} is {}, so it cannot release its slot.",
                    parked.code,
                    status_name(parked.status)
                ),
            ));
        }
        self.set_status(archived_session_id, CompanySessionStatus::Parked);
        self.set_status(parked_session_id, CompanySessionStatus::Archived);
        Ok(())
    }

    fn set_status(&mut self, session_id: &str, status: CompanySessionStatus) {
        if let Some(session) = self
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        {
            session.status = status;
        }
    }

    /// `now - Date.parse(lastUsedAt) >= idleParkSeconds * 1000`; an unparsable time never is.
    fn idle_long_enough(&self, session: &CompanySession, now_ms: i64) -> bool {
        parse_iso_millis(&session.last_used_at).is_some_and(|last_used| {
            now_ms.saturating_sub(last_used) >= self.limits.idle_park_seconds.saturating_mul(1000)
        })
    }

    /// Ids of the retained sessions matching `filter`, in insertion order.
    fn blockers(&self, filter: impl Fn(&CompanySession) -> bool) -> Vec<String> {
        self.retained_sessions()
            .filter(|session| filter(session))
            .map(|session| session.id.clone())
            .collect()
    }

    /// Best reusable session: SAME workstream, role and model only (an idle Worker of another
    /// workstream is not a fallback). The router's explicit target wins outright; otherwise an
    /// idle session beats a parked one, then the most recently used.
    fn select_reusable(&self, request: &SessionRequest) -> Option<&CompanySession> {
        let mut candidates: Vec<&CompanySession> = self
            .retained_sessions()
            .filter(|session| {
                reusable(session)
                    && session.role == request.role
                    && session.workstream_id == request.workstream_id
                    && session.requested_model == request.requested_model
            })
            .collect();
        if let Some(preferred) = candidates
            .iter()
            .find(|session| Some(&session.id) == request.prefer_session_id.as_ref())
        {
            return Some(preferred);
        }
        candidates.sort_by(|left, right| {
            if left.status != right.status {
                return if left.status == CompanySessionStatus::Idle {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            by_age(right, left).unwrap_or(Ordering::Equal)
        });
        candidates.first().copied()
    }
}

fn reuse(session: &CompanySession) -> AllocationDecision {
    let parked = session.status == CompanySessionStatus::Parked;
    AllocationDecision::Reuse {
        run_epoch: if parked {
            session.run_epoch + 1
        } else {
            session.run_epoch
        },
        reason: if parked {
            format!(
                "Reopen {}: same workstream and role, history preserved.",
                session.code
            )
        } else {
            format!(
                "Reuse idle {}: same workstream, role and model.",
                session.code
            )
        },
        session: Box::new(session.clone()),
    }
}

/// The facts a new session record needs; identity and code come from the caller.
fn mint_for(request: &SessionRequest, needs_runner: bool) -> AllocationDecisionMint {
    AllocationDecisionMint {
        role: request.role,
        workstream_id: request.workstream_id.clone(),
        requested_model: request.requested_model.clone(),
        status: if needs_runner {
            CompanySessionStatus::Starting
        } else {
            CompanySessionStatus::Parked
        },
    }
}

/// The wire name of a status, for the error messages Node interpolates.
fn status_name(status: CompanySessionStatus) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}
