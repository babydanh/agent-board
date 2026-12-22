// AUTO-GENERATED FROM core/asyncapi.yaml by scripts/generate-rust-messages.ts. DO NOT EDIT.
// Run `npm run asyncapi:generate:rust` to regenerate.

//! Board protocol messages (`ServerMessage`, `ClientMessage`) and the types they use.

// Generated code: shapes and names come from the schema, so style lints do not apply;
// correctness is covered by the round-trip tests in tests/roundtrip.rs.
#![allow(missing_docs, clippy::all, clippy::pedantic)]

use serde::{Deserialize, Serialize};

/// Every `ServerMessage` variant, tagged by its `type` field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    #[serde(rename = "providerCapabilities")]
    ProviderCapabilities(ProviderCapabilities),
    #[serde(rename = "agentCreated")]
    AgentCreated(AgentCreated),
    #[serde(rename = "agentClosed")]
    AgentClosed(AgentClosed),
    #[serde(rename = "agentSelected")]
    AgentSelected(AgentSelected),
    #[serde(rename = "existingAgents")]
    ExistingAgents(ExistingAgents),
    #[serde(rename = "agentStatus")]
    AgentStatus(AgentStatus),
    #[serde(rename = "agentToolStart")]
    AgentToolStart(AgentToolStart),
    #[serde(rename = "agentToolDone")]
    AgentToolDone(AgentToolDone),
    #[serde(rename = "agentToolsClear")]
    AgentToolsClear(AgentToolsClear),
    #[serde(rename = "agentToolPermission")]
    AgentToolPermission(AgentToolPermission),
    #[serde(rename = "agentToolPermissionClear")]
    AgentToolPermissionClear(AgentToolPermissionClear),
    #[serde(rename = "subagentToolStart")]
    SubagentToolStart(SubagentToolStart),
    #[serde(rename = "subagentToolDone")]
    SubagentToolDone(SubagentToolDone),
    #[serde(rename = "subagentClear")]
    SubagentClear(SubagentClear),
    #[serde(rename = "subagentToolPermission")]
    SubagentToolPermission(SubagentToolPermission),
    #[serde(rename = "agentTeamInfo")]
    AgentTeamInfo(AgentTeamInfo),
    #[serde(rename = "agentContextUsage")]
    AgentContextUsage(AgentContextUsage),
    #[serde(rename = "layoutLoaded")]
    LayoutLoaded(LayoutLoaded),
    #[serde(rename = "furnitureAssetsLoaded")]
    FurnitureAssetsLoaded(FurnitureAssetsLoaded),
    #[serde(rename = "characterSpritesLoaded")]
    CharacterSpritesLoaded(CharacterSpritesLoaded),
    #[serde(rename = "petSpritesLoaded")]
    PetSpritesLoaded(PetSpritesLoaded),
    #[serde(rename = "floorTilesLoaded")]
    FloorTilesLoaded(FloorTilesLoaded),
    #[serde(rename = "wallTilesLoaded")]
    WallTilesLoaded(WallTilesLoaded),
    #[serde(rename = "carpetTilesLoaded")]
    CarpetTilesLoaded(CarpetTilesLoaded),
    #[serde(rename = "officeAccess")]
    OfficeAccess(OfficeAccess),
    #[serde(rename = "settingsLoaded")]
    SettingsLoaded(SettingsLoaded),
    #[serde(rename = "bypassPermissionsUpdated")]
    BypassPermissionsUpdated(BypassPermissionsUpdated),
    #[serde(rename = "hooksStatus")]
    HooksStatus(HooksStatus),
    #[serde(rename = "hooksConsentRequest")]
    HooksConsentRequest(HooksConsentRequest),
    #[serde(rename = "externalAssetDirectoriesUpdated")]
    ExternalAssetDirectoriesUpdated(ExternalAssetDirectoriesUpdated),
    #[serde(rename = "areaMappingsLoaded")]
    AreaMappingsLoaded(AreaMappingsLoaded),
    #[serde(rename = "directoriesLoaded")]
    DirectoriesLoaded(DirectoriesLoaded),
    #[serde(rename = "directorySaved")]
    DirectorySaved(DirectorySaved),
    #[serde(rename = "directoryRejected")]
    DirectoryRejected(DirectoryRejected),
    #[serde(rename = "directorySuggestions")]
    DirectorySuggestions(DirectorySuggestions),
    #[serde(rename = "terminalAvailability")]
    TerminalAvailability(TerminalAvailability),
    #[serde(rename = "terminalSessionOpened")]
    TerminalSessionOpened(TerminalSessionOpened),
    #[serde(rename = "terminalSessionClosed")]
    TerminalSessionClosed(TerminalSessionClosed),
    #[serde(rename = "agentDiagnostics")]
    AgentDiagnostics(AgentDiagnostics),
    #[serde(rename = "companySnapshot")]
    CompanySnapshotMessage(CompanySnapshotMessage),
    #[serde(rename = "companyStateChanged")]
    CompanyStateChangedMessage(CompanyStateChangedMessage),
    #[serde(rename = "companyCommandResult")]
    CompanyCommandResultMessage(CompanyCommandResultMessage),
    #[serde(rename = "companyWorkItems")]
    CompanyWorkItemsMessage(CompanyWorkItemsMessage),
    #[serde(rename = "companySquad")]
    CompanySquadMessage(CompanySquadMessage),
    #[serde(rename = "companySquadLive")]
    CompanySquadLiveMessage(CompanySquadLiveMessage),
    #[serde(rename = "companyTextDelta")]
    CompanyTextDeltaMessage(CompanyTextDeltaMessage),
    #[serde(rename = "companySessionLog")]
    CompanySessionLogMessage(CompanySessionLogMessage),
    #[serde(rename = "herdrAgents")]
    HerdrAgentsMessage(HerdrAgentsMessage),
    #[serde(rename = "herdrScreen")]
    HerdrScreenMessage(HerdrScreenMessage),
    #[serde(rename = "browserReaperStatus")]
    BrowserReaperStatusMessage(BrowserReaperStatusMessage),
    #[serde(rename = "companySessionInfo")]
    CompanySessionInfoMessage(CompanySessionInfoMessage),
    #[serde(rename = "herdrInfo")]
    HerdrInfoMessage(HerdrInfoMessage),
    #[serde(rename = "companyModelCatalog")]
    CompanyModelCatalogMessage(CompanyModelCatalogMessage),
    #[serde(rename = "companyOmpSessions")]
    CompanyOmpSessionsMessage(CompanyOmpSessionsMessage),
    #[serde(rename = "companyWorkspaces")]
    CompanyWorkspacesMessage(CompanyWorkspacesMessage),
    #[serde(rename = "companyArtifactPage")]
    CompanyArtifactPageMessage(CompanyArtifactPageMessage),
    #[serde(rename = "companyFileList")]
    CompanyFileListMessage(CompanyFileListMessage),
    #[serde(rename = "companyFileRead")]
    CompanyFileReadMessage(CompanyFileReadMessage),
    #[serde(rename = "companyAttachmentUploaded")]
    CompanyAttachmentUploadedMessage(CompanyAttachmentUploadedMessage),
    #[serde(rename = "usageLimits")]
    UsageLimitsMessage(UsageLimitsMessage),
    #[serde(rename = "usageHistory")]
    UsageHistoryMessage(UsageHistoryMessage),
    #[serde(rename = "usageStats")]
    UsageStatsMessage(UsageStatsMessage),
    #[serde(rename = "usageClaude")]
    UsageClaudeMessage(UsageClaudeMessage),
    #[serde(rename = "ledgerSnapshot")]
    LedgerSnapshotMessage(LedgerSnapshotMessage),
    #[serde(rename = "ledgerOpenSpecSnapshot")]
    LedgerOpenSpecSnapshotMessage(LedgerOpenSpecSnapshotMessage),
    #[serde(rename = "ledgerOpenSpecFile")]
    LedgerOpenSpecFileMessage(LedgerOpenSpecFileMessage),
    #[serde(rename = "ledgerTimeline")]
    LedgerTimelineMessage(LedgerTimelineMessage),
    #[serde(rename = "ledgerFileDiff")]
    LedgerFileDiffMessage(LedgerFileDiffMessage),
    #[serde(rename = "ledgerFileHistory")]
    LedgerFileHistoryMessage(LedgerFileHistoryMessage),
    #[serde(rename = "ledgerCoordination")]
    LedgerCoordinationMessage(LedgerCoordinationMessage),
    #[serde(rename = "ledgerToolUsage")]
    LedgerToolUsageMessage(LedgerToolUsageMessage),
    #[serde(rename = "ledgerCommandResult")]
    LedgerCommandResultMessage(LedgerCommandResultMessage),
    #[serde(rename = "fleetSnapshot")]
    FleetSnapshotMessage(FleetSnapshotMessage),
    #[serde(rename = "fleetCommandResult")]
    FleetCommandResultMessage(FleetCommandResultMessage),
    #[serde(rename = "fleetTerminalOpened")]
    FleetTerminalOpenedMessage(FleetTerminalOpenedMessage),
    #[serde(rename = "fleetTaskCreated")]
    FleetTaskCreatedMessage(FleetTaskCreatedMessage),
    #[serde(rename = "fleetTaskCleaned")]
    FleetTaskCleanedMessage(FleetTaskCleanedMessage),
    #[serde(rename = "fleetLavishOpened")]
    FleetLavishOpenedMessage(FleetLavishOpenedMessage),
    #[serde(rename = "fleetDiff")]
    FleetDiffMessage(FleetDiffMessage),
    #[serde(rename = "fleetHistory")]
    FleetHistoryMessage(FleetHistoryMessage),
    #[serde(rename = "fleetCommandHistory")]
    FleetCommandHistoryMessage(FleetCommandHistoryMessage),
    #[serde(rename = "fleetCleanupPlan")]
    FleetCleanupPlanMessage(FleetCleanupPlanMessage),
    #[serde(rename = "fleetCleanupProgress")]
    FleetCleanupProgressMessage(FleetCleanupProgressMessage),
    #[serde(rename = "fleetCleanupDone")]
    FleetCleanupDoneMessage(FleetCleanupDoneMessage),
    #[serde(rename = "shareResult")]
    ShareResultMessage(ShareResultMessage),
    #[serde(rename = "projectTreeSnapshot")]
    ProjectTreeSnapshotMessage(ProjectTreeSnapshotMessage),
    #[serde(rename = "projectStoppedPage")]
    ProjectStoppedPageMessage(ProjectStoppedPageMessage),
    #[serde(rename = "projectDiff")]
    ProjectDiffMessage(ProjectDiffMessage),
    #[serde(rename = "projectSettings")]
    ProjectSettingsMessage(ProjectSettingsMessage),
    #[serde(rename = "projectCommandResult")]
    ProjectCommandResultMessage(ProjectCommandResultMessage),
    #[serde(rename = "projectSessionStartResult")]
    ProjectSessionStartResultMessage(ProjectSessionStartResultMessage),
    #[serde(rename = "projectSessionProgress")]
    ProjectSessionProgressMessage(ProjectSessionProgressMessage),
    #[serde(rename = "projectImageSaved")]
    ProjectImageSavedMessage(ProjectImageSavedMessage),
    #[serde(rename = "projectMergePreviewResult")]
    ProjectMergePreviewResultMessage(ProjectMergePreviewResultMessage),
    #[serde(rename = "projectBranchCompare")]
    ProjectBranchCompareMessage(ProjectBranchCompareMessage),
    #[serde(rename = "libraryClaudeRolesSnapshot")]
    LibraryClaudeRolesSnapshot(LibraryClaudeRolesSnapshot),
    #[serde(rename = "libraryAccountsSnapshot")]
    LibraryAccountsSnapshot(LibraryAccountsSnapshot),
    #[serde(rename = "librarySkillsSnapshot")]
    LibrarySkillsSnapshot(LibrarySkillsSnapshot),
    #[serde(rename = "libraryMcpSnapshot")]
    LibraryMcpSnapshot(LibraryMcpSnapshot),
    #[serde(rename = "libraryStorageSearchResult")]
    LibraryStorageSearchResult(LibraryStorageSearchResult),
    #[serde(rename = "librarySkillPreview")]
    LibrarySkillPreview(LibrarySkillPreview),
    #[serde(rename = "libraryCommandResult")]
    LibraryCommandResult(LibraryCommandResult),
    #[serde(rename = "terminalAttached")]
    TerminalAttachedMessage(TerminalAttachedMessage),
    #[serde(rename = "terminalSnapshot")]
    TerminalSnapshotMessage(TerminalSnapshotMessage),
    #[serde(rename = "terminalData")]
    TerminalDataMessage(TerminalDataMessage),
    #[serde(rename = "terminalClosed")]
    TerminalClosedMessage(TerminalClosedMessage),
}
impl ServerMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of the message.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        match self {
            Self::ProviderCapabilities(m) => m.validate(),
            Self::AgentCreated(m) => m.validate(),
            Self::AgentClosed(m) => m.validate(),
            Self::AgentSelected(m) => m.validate(),
            Self::ExistingAgents(m) => m.validate(),
            Self::AgentStatus(m) => m.validate(),
            Self::AgentToolStart(m) => m.validate(),
            Self::AgentToolDone(m) => m.validate(),
            Self::AgentToolsClear(m) => m.validate(),
            Self::AgentToolPermission(m) => m.validate(),
            Self::AgentToolPermissionClear(m) => m.validate(),
            Self::SubagentToolStart(m) => m.validate(),
            Self::SubagentToolDone(m) => m.validate(),
            Self::SubagentClear(m) => m.validate(),
            Self::SubagentToolPermission(m) => m.validate(),
            Self::AgentTeamInfo(m) => m.validate(),
            Self::AgentContextUsage(m) => m.validate(),
            Self::LayoutLoaded(m) => m.validate(),
            Self::FurnitureAssetsLoaded(m) => m.validate(),
            Self::CharacterSpritesLoaded(m) => m.validate(),
            Self::PetSpritesLoaded(m) => m.validate(),
            Self::FloorTilesLoaded(m) => m.validate(),
            Self::WallTilesLoaded(m) => m.validate(),
            Self::CarpetTilesLoaded(m) => m.validate(),
            Self::OfficeAccess(m) => m.validate(),
            Self::SettingsLoaded(m) => m.validate(),
            Self::BypassPermissionsUpdated(m) => m.validate(),
            Self::HooksStatus(m) => m.validate(),
            Self::HooksConsentRequest(m) => m.validate(),
            Self::ExternalAssetDirectoriesUpdated(m) => m.validate(),
            Self::AreaMappingsLoaded(m) => m.validate(),
            Self::DirectoriesLoaded(m) => m.validate(),
            Self::DirectorySaved(m) => m.validate(),
            Self::DirectoryRejected(m) => m.validate(),
            Self::DirectorySuggestions(m) => m.validate(),
            Self::TerminalAvailability(m) => m.validate(),
            Self::TerminalSessionOpened(m) => m.validate(),
            Self::TerminalSessionClosed(m) => m.validate(),
            Self::AgentDiagnostics(m) => m.validate(),
            Self::CompanySnapshotMessage(m) => m.validate(),
            Self::CompanyStateChangedMessage(m) => m.validate(),
            Self::CompanyCommandResultMessage(m) => m.validate(),
            Self::CompanyWorkItemsMessage(m) => m.validate(),
            Self::CompanySquadMessage(m) => m.validate(),
            Self::CompanySquadLiveMessage(m) => m.validate(),
            Self::CompanyTextDeltaMessage(m) => m.validate(),
            Self::CompanySessionLogMessage(m) => m.validate(),
            Self::HerdrAgentsMessage(m) => m.validate(),
            Self::HerdrScreenMessage(m) => m.validate(),
            Self::BrowserReaperStatusMessage(m) => m.validate(),
            Self::CompanySessionInfoMessage(m) => m.validate(),
            Self::HerdrInfoMessage(m) => m.validate(),
            Self::CompanyModelCatalogMessage(m) => m.validate(),
            Self::CompanyOmpSessionsMessage(m) => m.validate(),
            Self::CompanyWorkspacesMessage(m) => m.validate(),
            Self::CompanyArtifactPageMessage(m) => m.validate(),
            Self::CompanyFileListMessage(m) => m.validate(),
            Self::CompanyFileReadMessage(m) => m.validate(),
            Self::CompanyAttachmentUploadedMessage(m) => m.validate(),
            Self::UsageLimitsMessage(m) => m.validate(),
            Self::UsageHistoryMessage(m) => m.validate(),
            Self::UsageStatsMessage(m) => m.validate(),
            Self::UsageClaudeMessage(m) => m.validate(),
            Self::LedgerSnapshotMessage(m) => m.validate(),
            Self::LedgerOpenSpecSnapshotMessage(m) => m.validate(),
            Self::LedgerOpenSpecFileMessage(m) => m.validate(),
            Self::LedgerTimelineMessage(m) => m.validate(),
            Self::LedgerFileDiffMessage(m) => m.validate(),
            Self::LedgerFileHistoryMessage(m) => m.validate(),
            Self::LedgerCoordinationMessage(m) => m.validate(),
            Self::LedgerToolUsageMessage(m) => m.validate(),
            Self::LedgerCommandResultMessage(m) => m.validate(),
            Self::FleetSnapshotMessage(m) => m.validate(),
            Self::FleetCommandResultMessage(m) => m.validate(),
            Self::FleetTerminalOpenedMessage(m) => m.validate(),
            Self::FleetTaskCreatedMessage(m) => m.validate(),
            Self::FleetTaskCleanedMessage(m) => m.validate(),
            Self::FleetLavishOpenedMessage(m) => m.validate(),
            Self::FleetDiffMessage(m) => m.validate(),
            Self::FleetHistoryMessage(m) => m.validate(),
            Self::FleetCommandHistoryMessage(m) => m.validate(),
            Self::FleetCleanupPlanMessage(m) => m.validate(),
            Self::FleetCleanupProgressMessage(m) => m.validate(),
            Self::FleetCleanupDoneMessage(m) => m.validate(),
            Self::ShareResultMessage(m) => m.validate(),
            Self::ProjectTreeSnapshotMessage(m) => m.validate(),
            Self::ProjectStoppedPageMessage(m) => m.validate(),
            Self::ProjectDiffMessage(m) => m.validate(),
            Self::ProjectSettingsMessage(m) => m.validate(),
            Self::ProjectCommandResultMessage(m) => m.validate(),
            Self::ProjectSessionStartResultMessage(m) => m.validate(),
            Self::ProjectSessionProgressMessage(m) => m.validate(),
            Self::ProjectImageSavedMessage(m) => m.validate(),
            Self::ProjectMergePreviewResultMessage(m) => m.validate(),
            Self::ProjectBranchCompareMessage(m) => m.validate(),
            Self::LibraryClaudeRolesSnapshot(m) => m.validate(),
            Self::LibraryAccountsSnapshot(m) => m.validate(),
            Self::LibrarySkillsSnapshot(m) => m.validate(),
            Self::LibraryMcpSnapshot(m) => m.validate(),
            Self::LibraryStorageSearchResult(m) => m.validate(),
            Self::LibrarySkillPreview(m) => m.validate(),
            Self::LibraryCommandResult(m) => m.validate(),
            Self::TerminalAttachedMessage(m) => m.validate(),
            Self::TerminalSnapshotMessage(m) => m.validate(),
            Self::TerminalDataMessage(m) => m.validate(),
            Self::TerminalClosedMessage(m) => m.validate(),
        }
    }
}

/// Every `ClientMessage` variant, tagged by its `type` field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    #[serde(rename = "webviewReady")]
    WebviewReady(WebviewReady),
    #[serde(rename = "launchAgent")]
    LaunchAgent(LaunchAgent),
    #[serde(rename = "focusAgent")]
    FocusAgent(FocusAgent),
    #[serde(rename = "closeAgent")]
    CloseAgent(CloseAgent),
    #[serde(rename = "saveAgentSeats")]
    SaveAgentSeats(SaveAgentSeats),
    #[serde(rename = "saveLayout")]
    SaveLayout(SaveLayout),
    #[serde(rename = "setSoundEnabled")]
    SetSoundEnabled(SetSoundEnabled),
    #[serde(rename = "setLastSeenVersion")]
    SetLastSeenVersion(SetLastSeenVersion),
    #[serde(rename = "setAlwaysShowLabels")]
    SetAlwaysShowLabels(SetAlwaysShowLabels),
    #[serde(rename = "setGhostHeadlessAgents")]
    SetGhostHeadlessAgents(SetGhostHeadlessAgents),
    #[serde(rename = "setHooksEnabled")]
    SetHooksEnabled(SetHooksEnabled),
    #[serde(rename = "hooksConsentResponse")]
    HooksConsentResponse(HooksConsentResponse),
    #[serde(rename = "setHooksInfoShown")]
    SetHooksInfoShown(SetHooksInfoShown),
    #[serde(rename = "setWatchAllSessions")]
    SetWatchAllSessions(SetWatchAllSessions),
    #[serde(rename = "exportLayout")]
    ExportLayout(ExportLayout),
    #[serde(rename = "importLayout")]
    ImportLayout(ImportLayout),
    #[serde(rename = "openSessionsFolder")]
    OpenSessionsFolder(OpenSessionsFolder),
    #[serde(rename = "addExternalAssetDirectory")]
    AddExternalAssetDirectory(AddExternalAssetDirectory),
    #[serde(rename = "removeExternalAssetDirectory")]
    RemoveExternalAssetDirectory(RemoveExternalAssetDirectory),
    #[serde(rename = "saveAreaMappings")]
    SaveAreaMappings(SaveAreaMappings),
    #[serde(rename = "setShowAreas")]
    SetShowAreas(SetShowAreas),
    #[serde(rename = "setBypassPermissions")]
    SetBypassPermissions(SetBypassPermissions),
    #[serde(rename = "setShowHostDirectories")]
    SetShowHostDirectories(SetShowHostDirectories),
    #[serde(rename = "saveDirectory")]
    SaveDirectory(SaveDirectory),
    #[serde(rename = "removeDirectory")]
    RemoveDirectory(RemoveDirectory),
    #[serde(rename = "requestDirectorySuggestions")]
    RequestDirectorySuggestions(RequestDirectorySuggestions),
    #[serde(rename = "requestDiagnostics")]
    RequestDiagnostics(RequestDiagnostics),
    #[serde(rename = "companySnapshotRequest")]
    CompanySnapshotRequestMessage(CompanySnapshotRequestMessage),
    #[serde(rename = "companyPromptSubmit")]
    CompanyPromptSubmitMessage(CompanyPromptSubmitMessage),
    #[serde(rename = "companyContractDecision")]
    CompanyContractDecisionMessage(CompanyContractDecisionMessage),
    #[serde(rename = "companyQuestionAnswer")]
    CompanyQuestionAnswerMessage(CompanyQuestionAnswerMessage),
    #[serde(rename = "companySessionControl")]
    CompanySessionControlMessage(CompanySessionControlMessage),
    #[serde(rename = "companyPromptCancel")]
    CompanyPromptCancelMessage(CompanyPromptCancelMessage),
    #[serde(rename = "companyOmpSessionsRequest")]
    CompanyOmpSessionsRequestMessage(CompanyOmpSessionsRequestMessage),
    #[serde(rename = "companySessionResume")]
    CompanySessionResumeMessage(CompanySessionResumeMessage),
    #[serde(rename = "companyWorkspaceOpen")]
    CompanyWorkspaceOpenMessage(CompanyWorkspaceOpenMessage),
    #[serde(rename = "companySettingsUpdate")]
    CompanySettingsUpdateMessage(CompanySettingsUpdateMessage),
    #[serde(rename = "companyModelCatalogRequest")]
    CompanyModelCatalogRequestMessage(CompanyModelCatalogRequestMessage),
    #[serde(rename = "companyArtifactRequest")]
    CompanyArtifactRequestMessage(CompanyArtifactRequestMessage),
    #[serde(rename = "companyFileListRequest")]
    CompanyFileListRequestMessage(CompanyFileListRequestMessage),
    #[serde(rename = "companyFileReadRequest")]
    CompanyFileReadRequestMessage(CompanyFileReadRequestMessage),
    #[serde(rename = "companyAttachmentUpload")]
    CompanyAttachmentUploadMessage(CompanyAttachmentUploadMessage),
    #[serde(rename = "companySessionLogRequest")]
    CompanySessionLogRequestMessage(CompanySessionLogRequestMessage),
    #[serde(rename = "companySessionRename")]
    CompanySessionRenameMessage(CompanySessionRenameMessage),
    #[serde(rename = "companySessionInfoRequest")]
    CompanySessionInfoRequestMessage(CompanySessionInfoRequestMessage),
    #[serde(rename = "companyChatNew")]
    CompanyChatNewMessage(CompanyChatNewMessage),
    #[serde(rename = "companyViewMode")]
    CompanyViewModeMessage(CompanyViewModeMessage),
    #[serde(rename = "companyFolderPick")]
    CompanyFolderPickMessage(CompanyFolderPickMessage),
    #[serde(rename = "companyFolderName")]
    CompanyFolderNameMessage(CompanyFolderNameMessage),
    #[serde(rename = "companyFolderForget")]
    CompanyFolderForgetMessage(CompanyFolderForgetMessage),
    #[serde(rename = "companyWorkItemCreate")]
    CompanyWorkItemCreateMessage(CompanyWorkItemCreateMessage),
    #[serde(rename = "companyWorkItemAssign")]
    CompanyWorkItemAssignMessage(CompanyWorkItemAssignMessage),
    #[serde(rename = "companyWorkItemFollowUp")]
    CompanyWorkItemFollowUpMessage(CompanyWorkItemFollowUpMessage),
    #[serde(rename = "companyWorkItemMark")]
    CompanyWorkItemMarkMessage(CompanyWorkItemMarkMessage),
    #[serde(rename = "companyWorkItemCloudPush")]
    CompanyWorkItemCloudPushMessage(CompanyWorkItemCloudPushMessage),
    #[serde(rename = "companyWorkItemCloudPull")]
    CompanyWorkItemCloudPullMessage(CompanyWorkItemCloudPullMessage),
    #[serde(rename = "companyCloudIssueClose")]
    CompanyCloudIssueCloseMessage(CompanyCloudIssueCloseMessage),
    #[serde(rename = "companyWorkItemCancel")]
    CompanyWorkItemCancelMessage(CompanyWorkItemCancelMessage),
    #[serde(rename = "companyWorkItemDependencies")]
    CompanyWorkItemDependenciesMessage(CompanyWorkItemDependenciesMessage),
    #[serde(rename = "companyWorkItemJudge")]
    CompanyWorkItemJudgeMessage(CompanyWorkItemJudgeMessage),
    #[serde(rename = "companyWorkItemCleanWorktree")]
    CompanyWorkItemCleanWorktreeMessage(CompanyWorkItemCleanWorktreeMessage),
    #[serde(rename = "companyAgentRoleSet")]
    CompanyAgentRoleSetMessage(CompanyAgentRoleSetMessage),
    #[serde(rename = "companySquadSettingsSet")]
    CompanySquadSettingsSetMessage(CompanySquadSettingsSetMessage),
    #[serde(rename = "companySquadRequest")]
    CompanySquadRequestMessage(CompanySquadRequestMessage),
    #[serde(rename = "companySquadApprove")]
    CompanySquadApproveMessage(CompanySquadApproveMessage),
    #[serde(rename = "companySquadDismiss")]
    CompanySquadDismissMessage(CompanySquadDismissMessage),
    #[serde(rename = "companySquadCancel")]
    CompanySquadCancelMessage(CompanySquadCancelMessage),
    #[serde(rename = "companySquadRemove")]
    CompanySquadRemoveMessage(CompanySquadRemoveMessage),
    #[serde(rename = "companySquadRetry")]
    CompanySquadRetryMessage(CompanySquadRetryMessage),
    #[serde(rename = "companySquadReply")]
    CompanySquadReplyMessage(CompanySquadReplyMessage),
    #[serde(rename = "companySquadClose")]
    CompanySquadCloseMessage(CompanySquadCloseMessage),
    #[serde(rename = "companySquadClaudeCheck")]
    CompanySquadClaudeCheckMessage(CompanySquadClaudeCheckMessage),
    #[serde(rename = "ledgerViewRequest")]
    LedgerViewRequestMessage(LedgerViewRequestMessage),
    #[serde(rename = "ledgerOpenSpecRequest")]
    LedgerOpenSpecRequestMessage(LedgerOpenSpecRequestMessage),
    #[serde(rename = "ledgerOpenSpecFileRequest")]
    LedgerOpenSpecFileRequestMessage(LedgerOpenSpecFileRequestMessage),
    #[serde(rename = "ledgerTimelineRequest")]
    LedgerTimelineRequestMessage(LedgerTimelineRequestMessage),
    #[serde(rename = "ledgerFileDiffRequest")]
    LedgerFileDiffRequestMessage(LedgerFileDiffRequestMessage),
    #[serde(rename = "ledgerFileHistoryRequest")]
    LedgerFileHistoryRequestMessage(LedgerFileHistoryRequestMessage),
    #[serde(rename = "ledgerCoordinationRequest")]
    LedgerCoordinationRequestMessage(LedgerCoordinationRequestMessage),
    #[serde(rename = "ledgerToolUsageRequest")]
    LedgerToolUsageRequestMessage(LedgerToolUsageRequestMessage),
    #[serde(rename = "ledgerSendMessage")]
    LedgerSendMessage(LedgerSendMessage),
    #[serde(rename = "fleetRequest")]
    FleetRequestMessage(FleetRequestMessage),
    #[serde(rename = "fleetTerminalOpen")]
    FleetTerminalOpenMessage(FleetTerminalOpenMessage),
    #[serde(rename = "fleetTaskCreate")]
    FleetTaskCreateMessage(FleetTaskCreateMessage),
    #[serde(rename = "fleetTaskClean")]
    FleetTaskCleanMessage(FleetTaskCleanMessage),
    #[serde(rename = "fleetMachineWake")]
    FleetMachineWakeMessage(FleetMachineWakeMessage),
    #[serde(rename = "fleetLavishOpen")]
    FleetLavishOpenMessage(FleetLavishOpenMessage),
    #[serde(rename = "fleetLavishDelete")]
    FleetLavishDeleteMessage(FleetLavishDeleteMessage),
    #[serde(rename = "fleetSessionRestart")]
    FleetSessionRestartMessage(FleetSessionRestartMessage),
    #[serde(rename = "fleetDiffRequest")]
    FleetDiffRequestMessage(FleetDiffRequestMessage),
    #[serde(rename = "fleetHistoryRequest")]
    FleetHistoryRequestMessage(FleetHistoryRequestMessage),
    #[serde(rename = "fleetCommandQueue")]
    FleetCommandQueueMessage(FleetCommandQueueMessage),
    #[serde(rename = "fleetCommandHistoryRequest")]
    FleetCommandHistoryRequestMessage(FleetCommandHistoryRequestMessage),
    #[serde(rename = "fleetCleanupPlanRequest")]
    FleetCleanupPlanRequestMessage(FleetCleanupPlanRequestMessage),
    #[serde(rename = "fleetCleanupStart")]
    FleetCleanupStartMessage(FleetCleanupStartMessage),
    #[serde(rename = "fleetCloudCommentSend")]
    FleetCloudCommentSendMessage(FleetCloudCommentSendMessage),
    #[serde(rename = "fleetBranchAction")]
    FleetBranchActionMessage(FleetBranchActionMessage),
    #[serde(rename = "projectTreeRequest")]
    ProjectTreeRequestMessage(ProjectTreeRequestMessage),
    #[serde(rename = "projectNodeCreate")]
    ProjectNodeCreateMessage(ProjectNodeCreateMessage),
    #[serde(rename = "projectNodeUpdate")]
    ProjectNodeUpdateMessage(ProjectNodeUpdateMessage),
    #[serde(rename = "projectNodeDelete")]
    ProjectNodeDeleteMessage(ProjectNodeDeleteMessage),
    #[serde(rename = "projectNodeMove")]
    ProjectNodeMoveMessage(ProjectNodeMoveMessage),
    #[serde(rename = "projectDiffRequest")]
    ProjectDiffRequestMessage(ProjectDiffRequestMessage),
    #[serde(rename = "projectComment")]
    ProjectCommentMessage(ProjectCommentMessage),
    #[serde(rename = "projectSettingsRequest")]
    ProjectSettingsRequestMessage(ProjectSettingsRequestMessage),
    #[serde(rename = "projectSettingsSet")]
    ProjectSettingsSetMessage(ProjectSettingsSetMessage),
    #[serde(rename = "projectSettingsClear")]
    ProjectSettingsClearMessage(ProjectSettingsClearMessage),
    #[serde(rename = "projectSessionStart")]
    ProjectSessionStartMessage(ProjectSessionStartMessage),
    #[serde(rename = "projectSessionStop")]
    ProjectSessionStopMessage(ProjectSessionStopMessage),
    #[serde(rename = "projectSessionWake")]
    ProjectSessionWakeMessage(ProjectSessionWakeMessage),
    #[serde(rename = "projectStoppedRequest")]
    ProjectStoppedRequestMessage(ProjectStoppedRequestMessage),
    #[serde(rename = "projectImageSave")]
    ProjectImageSaveMessage(ProjectImageSaveMessage),
    #[serde(rename = "projectBranchCompareRequest")]
    ProjectBranchCompareRequestMessage(ProjectBranchCompareRequestMessage),
    #[serde(rename = "projectMergePreviewRequest")]
    ProjectMergePreviewRequestMessage(ProjectMergePreviewRequestMessage),
    #[serde(rename = "shareCreate")]
    ShareCreateMessage(ShareCreateMessage),
    #[serde(rename = "shareRevoke")]
    ShareRevokeMessage(ShareRevokeMessage),
    #[serde(rename = "shareListRequest")]
    ShareListRequestMessage(ShareListRequestMessage),
    #[serde(rename = "librarySnapshotRequest")]
    LibrarySnapshotRequest(LibrarySnapshotRequest),
    #[serde(rename = "librarySkillPreviewRequest")]
    LibrarySkillPreviewRequest(LibrarySkillPreviewRequest),
    #[serde(rename = "libraryClaudeRoleSet")]
    LibraryClaudeRoleSet(LibraryClaudeRoleSet),
    #[serde(rename = "librarySkillModeSet")]
    LibrarySkillModeSet(LibrarySkillModeSet),
    #[serde(rename = "libraryStorageSearchRequest")]
    LibraryStorageSearchRequest(LibraryStorageSearchRequest),
    #[serde(rename = "libraryWorkItemRestore")]
    LibraryWorkItemRestore(LibraryWorkItemRestore),
    #[serde(rename = "libraryAccountLogin")]
    LibraryAccountLogin(LibraryAccountLogin),
    #[serde(rename = "libraryMcpCheckRequest")]
    LibraryMcpCheckRequest(LibraryMcpCheckRequest),
    #[serde(rename = "herdrRead")]
    HerdrReadMessage(HerdrReadMessage),
    #[serde(rename = "herdrPrompt")]
    HerdrPromptMessage(HerdrPromptMessage),
    #[serde(rename = "herdrKeys")]
    HerdrKeysMessage(HerdrKeysMessage),
    #[serde(rename = "herdrFocus")]
    HerdrFocusMessage(HerdrFocusMessage),
    #[serde(rename = "herdrRename")]
    HerdrRenameMessage(HerdrRenameMessage),
    #[serde(rename = "herdrInfoRequest")]
    HerdrInfoRequestMessage(HerdrInfoRequestMessage),
    #[serde(rename = "herdrClose")]
    HerdrCloseMessage(HerdrCloseMessage),
    #[serde(rename = "herdrWake")]
    HerdrWakeMessage(HerdrWakeMessage),
    #[serde(rename = "herdrWatch")]
    HerdrWatchMessage(HerdrWatchMessage),
    #[serde(rename = "browserReaperReapNow")]
    BrowserReaperReapNow(BrowserReaperReapNow),
    #[serde(rename = "usageLimitsRequest")]
    UsageLimitsRequestMessage(UsageLimitsRequestMessage),
    #[serde(rename = "usageHistoryRequest")]
    UsageHistoryRequestMessage(UsageHistoryRequestMessage),
    #[serde(rename = "usageStatsRequest")]
    UsageStatsRequestMessage(UsageStatsRequestMessage),
    #[serde(rename = "usageClaudeRequest")]
    UsageClaudeRequestMessage(UsageClaudeRequestMessage),
    #[serde(rename = "terminalAttach")]
    TerminalAttachMessage(TerminalAttachMessage),
    #[serde(rename = "terminalInput")]
    TerminalInputMessage(TerminalInputMessage),
    #[serde(rename = "terminalResize")]
    TerminalResizeMessage(TerminalResizeMessage),
    #[serde(rename = "terminalDetach")]
    TerminalDetachMessage(TerminalDetachMessage),
}
impl ClientMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of the message.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        match self {
            Self::WebviewReady(m) => m.validate(),
            Self::LaunchAgent(m) => m.validate(),
            Self::FocusAgent(m) => m.validate(),
            Self::CloseAgent(m) => m.validate(),
            Self::SaveAgentSeats(m) => m.validate(),
            Self::SaveLayout(m) => m.validate(),
            Self::SetSoundEnabled(m) => m.validate(),
            Self::SetLastSeenVersion(m) => m.validate(),
            Self::SetAlwaysShowLabels(m) => m.validate(),
            Self::SetGhostHeadlessAgents(m) => m.validate(),
            Self::SetHooksEnabled(m) => m.validate(),
            Self::HooksConsentResponse(m) => m.validate(),
            Self::SetHooksInfoShown(m) => m.validate(),
            Self::SetWatchAllSessions(m) => m.validate(),
            Self::ExportLayout(m) => m.validate(),
            Self::ImportLayout(m) => m.validate(),
            Self::OpenSessionsFolder(m) => m.validate(),
            Self::AddExternalAssetDirectory(m) => m.validate(),
            Self::RemoveExternalAssetDirectory(m) => m.validate(),
            Self::SaveAreaMappings(m) => m.validate(),
            Self::SetShowAreas(m) => m.validate(),
            Self::SetBypassPermissions(m) => m.validate(),
            Self::SetShowHostDirectories(m) => m.validate(),
            Self::SaveDirectory(m) => m.validate(),
            Self::RemoveDirectory(m) => m.validate(),
            Self::RequestDirectorySuggestions(m) => m.validate(),
            Self::RequestDiagnostics(m) => m.validate(),
            Self::CompanySnapshotRequestMessage(m) => m.validate(),
            Self::CompanyPromptSubmitMessage(m) => m.validate(),
            Self::CompanyContractDecisionMessage(m) => m.validate(),
            Self::CompanyQuestionAnswerMessage(m) => m.validate(),
            Self::CompanySessionControlMessage(m) => m.validate(),
            Self::CompanyPromptCancelMessage(m) => m.validate(),
            Self::CompanyOmpSessionsRequestMessage(m) => m.validate(),
            Self::CompanySessionResumeMessage(m) => m.validate(),
            Self::CompanyWorkspaceOpenMessage(m) => m.validate(),
            Self::CompanySettingsUpdateMessage(m) => m.validate(),
            Self::CompanyModelCatalogRequestMessage(m) => m.validate(),
            Self::CompanyArtifactRequestMessage(m) => m.validate(),
            Self::CompanyFileListRequestMessage(m) => m.validate(),
            Self::CompanyFileReadRequestMessage(m) => m.validate(),
            Self::CompanyAttachmentUploadMessage(m) => m.validate(),
            Self::CompanySessionLogRequestMessage(m) => m.validate(),
            Self::CompanySessionRenameMessage(m) => m.validate(),
            Self::CompanySessionInfoRequestMessage(m) => m.validate(),
            Self::CompanyChatNewMessage(m) => m.validate(),
            Self::CompanyViewModeMessage(m) => m.validate(),
            Self::CompanyFolderPickMessage(m) => m.validate(),
            Self::CompanyFolderNameMessage(m) => m.validate(),
            Self::CompanyFolderForgetMessage(m) => m.validate(),
            Self::CompanyWorkItemCreateMessage(m) => m.validate(),
            Self::CompanyWorkItemAssignMessage(m) => m.validate(),
            Self::CompanyWorkItemFollowUpMessage(m) => m.validate(),
            Self::CompanyWorkItemMarkMessage(m) => m.validate(),
            Self::CompanyWorkItemCloudPushMessage(m) => m.validate(),
            Self::CompanyWorkItemCloudPullMessage(m) => m.validate(),
            Self::CompanyCloudIssueCloseMessage(m) => m.validate(),
            Self::CompanyWorkItemCancelMessage(m) => m.validate(),
            Self::CompanyWorkItemDependenciesMessage(m) => m.validate(),
            Self::CompanyWorkItemJudgeMessage(m) => m.validate(),
            Self::CompanyWorkItemCleanWorktreeMessage(m) => m.validate(),
            Self::CompanyAgentRoleSetMessage(m) => m.validate(),
            Self::CompanySquadSettingsSetMessage(m) => m.validate(),
            Self::CompanySquadRequestMessage(m) => m.validate(),
            Self::CompanySquadApproveMessage(m) => m.validate(),
            Self::CompanySquadDismissMessage(m) => m.validate(),
            Self::CompanySquadCancelMessage(m) => m.validate(),
            Self::CompanySquadRemoveMessage(m) => m.validate(),
            Self::CompanySquadRetryMessage(m) => m.validate(),
            Self::CompanySquadReplyMessage(m) => m.validate(),
            Self::CompanySquadCloseMessage(m) => m.validate(),
            Self::CompanySquadClaudeCheckMessage(m) => m.validate(),
            Self::LedgerViewRequestMessage(m) => m.validate(),
            Self::LedgerOpenSpecRequestMessage(m) => m.validate(),
            Self::LedgerOpenSpecFileRequestMessage(m) => m.validate(),
            Self::LedgerTimelineRequestMessage(m) => m.validate(),
            Self::LedgerFileDiffRequestMessage(m) => m.validate(),
            Self::LedgerFileHistoryRequestMessage(m) => m.validate(),
            Self::LedgerCoordinationRequestMessage(m) => m.validate(),
            Self::LedgerToolUsageRequestMessage(m) => m.validate(),
            Self::LedgerSendMessage(m) => m.validate(),
            Self::FleetRequestMessage(m) => m.validate(),
            Self::FleetTerminalOpenMessage(m) => m.validate(),
            Self::FleetTaskCreateMessage(m) => m.validate(),
            Self::FleetTaskCleanMessage(m) => m.validate(),
            Self::FleetMachineWakeMessage(m) => m.validate(),
            Self::FleetLavishOpenMessage(m) => m.validate(),
            Self::FleetLavishDeleteMessage(m) => m.validate(),
            Self::FleetSessionRestartMessage(m) => m.validate(),
            Self::FleetDiffRequestMessage(m) => m.validate(),
            Self::FleetHistoryRequestMessage(m) => m.validate(),
            Self::FleetCommandQueueMessage(m) => m.validate(),
            Self::FleetCommandHistoryRequestMessage(m) => m.validate(),
            Self::FleetCleanupPlanRequestMessage(m) => m.validate(),
            Self::FleetCleanupStartMessage(m) => m.validate(),
            Self::FleetCloudCommentSendMessage(m) => m.validate(),
            Self::FleetBranchActionMessage(m) => m.validate(),
            Self::ProjectTreeRequestMessage(m) => m.validate(),
            Self::ProjectNodeCreateMessage(m) => m.validate(),
            Self::ProjectNodeUpdateMessage(m) => m.validate(),
            Self::ProjectNodeDeleteMessage(m) => m.validate(),
            Self::ProjectNodeMoveMessage(m) => m.validate(),
            Self::ProjectDiffRequestMessage(m) => m.validate(),
            Self::ProjectCommentMessage(m) => m.validate(),
            Self::ProjectSettingsRequestMessage(m) => m.validate(),
            Self::ProjectSettingsSetMessage(m) => m.validate(),
            Self::ProjectSettingsClearMessage(m) => m.validate(),
            Self::ProjectSessionStartMessage(m) => m.validate(),
            Self::ProjectSessionStopMessage(m) => m.validate(),
            Self::ProjectSessionWakeMessage(m) => m.validate(),
            Self::ProjectStoppedRequestMessage(m) => m.validate(),
            Self::ProjectImageSaveMessage(m) => m.validate(),
            Self::ProjectBranchCompareRequestMessage(m) => m.validate(),
            Self::ProjectMergePreviewRequestMessage(m) => m.validate(),
            Self::ShareCreateMessage(m) => m.validate(),
            Self::ShareRevokeMessage(m) => m.validate(),
            Self::ShareListRequestMessage(m) => m.validate(),
            Self::LibrarySnapshotRequest(m) => m.validate(),
            Self::LibrarySkillPreviewRequest(m) => m.validate(),
            Self::LibraryClaudeRoleSet(m) => m.validate(),
            Self::LibrarySkillModeSet(m) => m.validate(),
            Self::LibraryStorageSearchRequest(m) => m.validate(),
            Self::LibraryWorkItemRestore(m) => m.validate(),
            Self::LibraryAccountLogin(m) => m.validate(),
            Self::LibraryMcpCheckRequest(m) => m.validate(),
            Self::HerdrReadMessage(m) => m.validate(),
            Self::HerdrPromptMessage(m) => m.validate(),
            Self::HerdrKeysMessage(m) => m.validate(),
            Self::HerdrFocusMessage(m) => m.validate(),
            Self::HerdrRenameMessage(m) => m.validate(),
            Self::HerdrInfoRequestMessage(m) => m.validate(),
            Self::HerdrCloseMessage(m) => m.validate(),
            Self::HerdrWakeMessage(m) => m.validate(),
            Self::HerdrWatchMessage(m) => m.validate(),
            Self::BrowserReaperReapNow(m) => m.validate(),
            Self::UsageLimitsRequestMessage(m) => m.validate(),
            Self::UsageHistoryRequestMessage(m) => m.validate(),
            Self::UsageStatsRequestMessage(m) => m.validate(),
            Self::UsageClaudeRequestMessage(m) => m.validate(),
            Self::TerminalAttachMessage(m) => m.validate(),
            Self::TerminalInputMessage(m) => m.validate(),
            Self::TerminalResizeMessage(m) => m.validate(),
            Self::TerminalDetachMessage(m) => m.validate(),
        }
    }
}

/// Sent once after `webviewReady`, before any agent messages. Tells the client
/// which tool names should render with the "reading" animation and which spawn
/// sub-agent characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderCapabilities {
    /// Tool names that should render the reading animation (vs typing).
    #[serde(rename = "readingTools")]
    pub reading_tools: Vec<String>,
    /// Tool names that spawn sub-agent characters (e.g. Task, Agent).
    #[serde(rename = "subagentToolNames")]
    pub subagent_tool_names: Vec<String>,
}
impl ProviderCapabilities {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// A new agent has appeared in the office.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCreated {
    pub id: i64,
    #[serde(
        rename = "directoryName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub directory_name: Option<String>,
    #[serde(
        rename = "isExternal",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_external: Option<bool>,
    /// Server-assigned character palette index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<i64>,
    /// Server-assigned hue shift in degrees (0-360).
    #[serde(rename = "hueShift", default, skip_serializing_if = "Option::is_none")]
    pub hue_shift: Option<i64>,
}
impl AgentCreated {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// An agent has been removed from the office.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentClosed {
    pub id: i64,
}
impl AgentClosed {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// An agent's terminal was focused (VS Code only). UI should highlight it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSelected {
    pub id: i64,
}
impl AgentSelected {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Seat metadata associated with an agent (palette index, hue shift, seat ID).
/// Used in `existingAgents.agentMeta`. All fields optional because some agents
/// may not have a seat assignment yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSeatMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<i64>,
    #[serde(rename = "hueShift", default, skip_serializing_if = "Option::is_none")]
    pub hue_shift: Option<i64>,
    #[serde(rename = "seatId", default, skip_serializing_if = "Option::is_none")]
    pub seat_id: Option<String>,
}
impl AgentSeatMeta {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Snapshot of all current agents. Sent on initial connect and after agent set
/// changes that the client missed. Includes seat/palette assignments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExistingAgents {
    pub agents: Vec<i64>,
    /// Map of agent ID (string) to seat metadata.
    #[serde(rename = "agentMeta")]
    pub agent_meta: std::collections::BTreeMap<String, AgentSeatMeta>,
    /// Map of agent ID (string) to Directory name.
    #[serde(rename = "directoryNames")]
    pub directory_names: std::collections::BTreeMap<String, String>,
    /// Map of agent ID (string) to external flag.
    #[serde(rename = "externalAgents")]
    pub external_agents: std::collections::BTreeMap<String, bool>,
}
impl ExistingAgents {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Activity state of an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentActivityStatus {
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "waiting")]
    Waiting,
}

/// Active vs waiting state for an agent (drives character animation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentStatus {
    pub id: i64,
    /// Activity state of an agent.
    pub status: AgentActivityStatus,
    /// Only meaningful when status is "waiting". True when the agent went idle waiting on the user (drives the "Waiting for input" label); absent/false means the agent finished its turn ("Done").
    #[serde(
        rename = "awaitingInput",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub awaiting_input: Option<bool>,
}
impl AgentStatus {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Agent began executing a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolStart {
    pub id: i64,
    #[serde(rename = "toolId")]
    pub tool_id: String,
    /// Human-readable status to display (e.g. "Reading foo.ts").
    pub status: String,
    #[serde(rename = "toolName", default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(
        rename = "permissionActive",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_active: Option<bool>,
    #[serde(
        rename = "runInBackground",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub run_in_background: Option<bool>,
    /// True when this spawn tool call carries a name, making the spawn a Teammate-to-be. The office must not create a Subtask sub-character for it — a teammate character will represent the spawn instead.
    #[serde(
        rename = "isTeammateSpawn",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_teammate_spawn: Option<bool>,
}
impl AgentToolStart {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Agent finished executing a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolDone {
    pub id: i64,
    #[serde(rename = "toolId")]
    pub tool_id: String,
}
impl AgentToolDone {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// All foreground tools cleared (turn end). Background agents preserved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolsClear {
    pub id: i64,
}
impl AgentToolsClear {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Permission prompt detected for the agent's current tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolPermission {
    pub id: i64,
}
impl AgentToolPermission {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Permission prompt resolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolPermissionClear {
    pub id: i64,
}
impl AgentToolPermissionClear {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Sub-agent (e.g. Task) started a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentToolStart {
    pub id: i64,
    #[serde(rename = "parentToolId")]
    pub parent_tool_id: String,
    #[serde(rename = "toolId")]
    pub tool_id: String,
    pub status: String,
}
impl SubagentToolStart {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Sub-agent finished a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentToolDone {
    pub id: i64,
    #[serde(rename = "parentToolId")]
    pub parent_tool_id: String,
    #[serde(rename = "toolId")]
    pub tool_id: String,
}
impl SubagentToolDone {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// A sub-agent task completed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentClear {
    pub id: i64,
    #[serde(rename = "parentToolId")]
    pub parent_tool_id: String,
}
impl SubagentClear {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Permission prompt for a sub-agent's tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentToolPermission {
    pub id: i64,
    #[serde(rename = "parentToolId")]
    pub parent_tool_id: String,
}
impl SubagentToolPermission {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Agent Teams metadata (lead, teammate, tmux usage).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTeamInfo {
    pub id: i64,
    #[serde(rename = "teamName", default, skip_serializing_if = "Option::is_none")]
    pub team_name: Option<String>,
    #[serde(rename = "agentName", default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(
        rename = "isTeamLead",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_team_lead: Option<bool>,
    #[serde(
        rename = "leadAgentId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub lead_agent_id: Option<i64>,
    #[serde(
        rename = "teamUsesTmux",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub team_uses_tmux: Option<bool>,
}
impl AgentTeamInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// How much of the agent's context window is in use, as of its most recent
/// turn. A snapshot, NOT a running total: it falls when the session
/// compacts or clears. `maxContextTokens` is the runtime's best estimate of
/// the window size — transcripts don't state it, so it starts at the
/// default and widens (never shrinks) once a larger context is observed.
/// Sent for every agent, including leads and teammates; sub-agents have no
/// session of their own and never report it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentContextUsage {
    pub id: i64,
    #[serde(rename = "contextTokens")]
    pub context_tokens: i64,
    #[serde(rename = "maxContextTokens")]
    pub max_context_tokens: i64,
}
impl AgentContextUsage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Office layout (tiles, furniture, colors). `null` when no layout file or
/// bundled default exists. `wasReset` is true when the bundled default
/// replaced an outdated user layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutLoaded {
    #[serde(deserialize_with = "Option::deserialize")]
    pub layout: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(rename = "wasReset", default, skip_serializing_if = "Option::is_none")]
    pub was_reset: Option<bool>,
}
impl LayoutLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// One entry in the furniture catalog (sent in `furnitureAssetsLoaded`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurnitureAssetMessage {
    pub id: String,
    pub name: String,
    pub label: String,
    pub category: String,
    pub file: String,
    pub width: i64,
    pub height: i64,
    #[serde(rename = "footprintW")]
    pub footprint_w: i64,
    #[serde(rename = "footprintH")]
    pub footprint_h: i64,
    #[serde(rename = "isDesk")]
    pub is_desk: bool,
    #[serde(rename = "canPlaceOnWalls")]
    pub can_place_on_walls: bool,
    #[serde(rename = "groupId", default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(
        rename = "canPlaceOnSurfaces",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub can_place_on_surfaces: Option<bool>,
    #[serde(
        rename = "backgroundTiles",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub background_tiles: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(
        rename = "mirrorSide",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub mirror_side: Option<bool>,
    #[serde(
        rename = "rotationScheme",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub rotation_scheme: Option<String>,
    #[serde(
        rename = "animationGroup",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub animation_group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
}
impl FurnitureAssetMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Furniture catalog and sprite data, sent once after webviewReady.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurnitureAssetsLoaded {
    pub catalog: Vec<FurnitureAssetMessage>,
    /// Map of furniture asset ID to its sprite (2D hex string array).
    pub sprites: std::collections::BTreeMap<String, Vec<Vec<String>>>,
}
impl FurnitureAssetsLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// One palette's character sprites as 3D hex-string arrays (frames × rows × pixels).
/// Three direction sets per palette: down, up, right (left is rendered as flipped right).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterSpriteSet {
    pub down: Vec<Vec<Vec<String>>>,
    pub up: Vec<Vec<Vec<String>>>,
    pub right: Vec<Vec<Vec<String>>>,
}
impl CharacterSpriteSet {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Pre-colored character sprite sets (6 palettes), sent once at startup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterSpritesLoaded {
    pub characters: Vec<CharacterSpriteSet>,
}
impl CharacterSpritesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// One pet's frames keyed by direction + state. All arrays are 3D hex-string arrays (frames × rows × pixels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetSpriteFrameSet {
    /// 3 frames at 16×32 pixels.
    #[serde(rename = "walkDown")]
    pub walk_down: Vec<Vec<Vec<String>>>,
    /// 3 frames at 16×32 pixels.
    #[serde(rename = "idleDown")]
    pub idle_down: Vec<Vec<Vec<String>>>,
    /// 3 frames at 16×32 pixels.
    #[serde(rename = "walkUp")]
    pub walk_up: Vec<Vec<Vec<String>>>,
    /// 3 frames at 16×32 pixels.
    #[serde(rename = "idleUp")]
    pub idle_up: Vec<Vec<Vec<String>>>,
    /// 3 frames at 32×32 pixels.
    #[serde(rename = "walkRight")]
    pub walk_right: Vec<Vec<Vec<String>>>,
}
impl PetSpriteFrameSet {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Pet sprite frame sets and display names, sent once after webviewReady (between characterSpritesLoaded and floorTilesLoaded).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetSpritesLoaded {
    /// One frame-set per loaded pet, indexed by petType.
    pub pets: Vec<PetSpriteFrameSet>,
    /// Display names parallel-indexed to `pets` (sourced from each pet's manifest.json).
    #[serde(rename = "petNames")]
    pub pet_names: Vec<String>,
}
impl PetSpritesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Floor tile sprites (7 patterns).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorTilesLoaded {
    /// Array of 2D hex string arrays (one per pattern).
    pub sprites: Vec<Vec<Vec<String>>>,
}
impl FloorTilesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Wall auto-tile sprite sets (16 bitmask pieces).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallTilesLoaded {
    /// Array of wall tile sets; each set is an array of 2D hex string arrays.
    pub sets: Vec<Vec<Vec<Vec<String>>>>,
}
impl WallTilesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Carpet auto-tile sprite sets (16 marching-squares pieces per variant).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarpetTilesLoaded {
    /// Array of carpet variants; each variant is an array of 2D hex string arrays.
    pub sets: Vec<Vec<Vec<Vec<String>>>>,
}
impl CarpetTilesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Whether this connection may change anything. A read-only office (no valid server token, or a Host outside the allowlist) can load and watch the office but every change it sends is refused, so the client hides the controls that would send one. Sent first on webviewReady; a client that never receives it is not read-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfficeAccess {
    #[serde(rename = "readOnly")]
    pub read_only: bool,
}
impl OfficeAccess {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// All persisted user-level settings, sent once on connect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsLoaded {
    #[serde(rename = "soundEnabled")]
    pub sound_enabled: bool,
    #[serde(rename = "lastSeenVersion")]
    pub last_seen_version: String,
    #[serde(rename = "extensionVersion")]
    pub extension_version: String,
    #[serde(rename = "watchAllSessions")]
    pub watch_all_sessions: bool,
    #[serde(rename = "alwaysShowLabels")]
    pub always_show_labels: bool,
    #[serde(rename = "ghostHeadlessAgents")]
    pub ghost_headless_agents: bool,
    #[serde(rename = "hooksEnabled")]
    pub hooks_enabled: bool,
    #[serde(rename = "hooksInfoShown")]
    pub hooks_info_shown: bool,
    #[serde(rename = "externalAssetDirectories")]
    pub external_asset_directories: Vec<String>,
    #[serde(rename = "showAreas")]
    pub show_areas: bool,
    /// Persistent per-host permission posture. While true, every launch on this host runs the CLI with its skip-permissions flag.
    #[serde(rename = "bypassPermissions")]
    pub bypass_permissions: bool,
    /// Persistent per-host choice whether the host's own Directories (VS Code's workspace folders, standalone's start directory) are listed in `directoriesLoaded`. Off by default.
    #[serde(rename = "showHostDirectories")]
    pub show_host_directories: bool,
}
impl SettingsLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The host's skip-permissions posture changed (an accepted
/// `setBypassPermissions`). Broadcast to every connected office, the one
/// that sent it included, so every Settings toggle shows the posture the
/// next launch will actually use. `enabled` is the persisted value read
/// back after the write, not an echo of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BypassPermissionsUpdated {
    pub enabled: bool,
}
impl BypassPermissionsUpdated {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Actual hook installation state, as opposed to the hooksEnabled
/// preference in SettingsLoaded. The two can disagree: hooksEnabled
/// defaults to true while first-run consent is still pending and nothing
/// is installed yet. Sent after the connect handshake and whenever the
/// install state changes (consent granted, settings toggle, uninstall).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HooksStatus {
    /// The hook provider this install state is about (HookProvider.id, e.g. "claude"). Consumers keyed on install state must never mix one provider's status into another's — the Intro's install verdict in particular reads only the provider it asked about.
    #[serde(rename = "providerId")]
    pub provider_id: String,
    pub installed: bool,
}
impl HooksStatus {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Ask this client to run the first-run hooks consent dialog. Sent during the
/// `webviewReady` handshake when the hooks preference is on, consent has not
/// been recorded, and nothing of ours is installed — and, in standalone, only
/// on privileged (tokened) connections, since an untokened spectator could not
/// act on it anyway (its `hooksConsentResponse` would be ignored).
///
/// Carries the provider being asked about and its disclosure copy so the
/// client renders the server's exact terms (the provider's
/// consentDisclosure(), shared with no client-side duplicate to drift).
/// The client answers with `hooksConsentResponse`, echoing the providerId;
/// dismissing the dialog sends nothing and the request fires again on the
/// next connect. One request per provider that needs an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HooksConsentRequest {
    /// The hook provider whose install is being approved (HookProvider.id). The client never originates this value — it echoes it back in its `hooksConsentResponse`.
    #[serde(rename = "providerId")]
    pub provider_id: String,
    /// One-sentence summary of what is being approved.
    pub headline: String,
    /// Full disclosure body (what is written, what data moves, how to undo),
    /// paragraphs separated by blank lines.
    pub disclosure: String,
}
impl HooksConsentRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// External asset directory list changed (after add/remove).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalAssetDirectoriesUpdated {
    pub dirs: Vec<String>,
}
impl ExternalAssetDirectoriesUpdated {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Directory-to-Area mappings. Directory names map to one or more Area
/// labels; new agents from that Directory prefer seats inside those Areas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaMappingsLoaded {
    /// Map of Directory name (string) to array of Area labels.
    pub mappings: std::collections::BTreeMap<String, Vec<String>>,
}
impl AreaMappingsLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Where a Directory came from. `host` entries are contributed by the host
/// and are read-only in the office; `user` entries are defined by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DirectorySource {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "host")]
    Host,
}

/// A named filesystem location agents can be launched into. `source` marks
/// where the entry came from: `host` entries are contributed by the host
/// (VS Code's workspace folders, standalone's start directory) and are
/// read-only in the office; `user` entries are defined by the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directory {
    pub name: String,
    pub path: String,
    /// Where a Directory came from. `host` entries are contributed by the host
    /// and are read-only in the office; `user` entries are defined by the user.
    pub source: DirectorySource,
}
impl Directory {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The Directories agents can be launched into: the union of the user-defined
/// entries (machine-wide, shared by every host) and the host's own native
/// context, contributed as `source: host` entries — VS Code its workspace
/// folders, standalone the directory the server was started from. Deduped by
/// path with the user-defined entry winning, and ordered alphabetically by
/// name.
///
/// Rebroadcast to every connected office after every Directory mutation
/// (`saveDirectory`, `removeDirectory`). A client learns its own delete
/// succeeded from this; a save is acked separately by `directorySaved`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoriesLoaded {
    pub directories: Vec<Directory>,
}
impl DirectoriesLoaded {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// A `saveDirectory` was accepted and persisted. Sent point-to-point to the
/// requesting client (never broadcast), right after the `directoriesLoaded`
/// rebroadcast. Carries the entry exactly as stored: the host resolves the
/// path (tilde expansion, absolute resolution) and names an unnamed entry
/// after the resolved basename, so `directory.name` can differ from
/// anything the client typed. Area mappings are keyed by Directory name,
/// so a client assigning Areas in the same save keys them by this name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorySaved {
    /// A named filesystem location agents can be launched into. `source` marks
    /// where the entry came from: `host` entries are contributed by the host
    /// (VS Code's workspace folders, standalone's start directory) and are
    /// read-only in the office; `user` entries are defined by the user.
    pub directory: Directory,
}
impl DirectorySaved {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// A `saveDirectory` failed host-side validation, or a `saveDirectory` /
/// `removeDirectory` could not be written to the shared config. Sent
/// point-to-point to the requesting client (never broadcast) and nothing
/// changed on disk; the Directory modal stays open and shows `reason` inline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoryRejected {
    /// The path exactly as submitted, before tilde expansion.
    pub path: String,
    /// Human-readable cause, shown inline in the Directory modal.
    pub reason: String,
}
impl DirectoryRejected {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Candidate paths for the Directory modal, recovered from the working
/// directories recorded in the coding agent's own session transcripts across
/// every session root — places the user has already run agents in, so adding
/// a Directory on a phone rarely means typing one out.
///
/// Sent point-to-point in reply to `requestDirectorySuggestions` (never
/// broadcast). Already deduped, existence-checked and stripped of anything
/// already in the Directory union, so the modal renders the list as-is; an
/// empty list means the modal shows no suggestions section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorySuggestions {
    /// Absolute directory paths, ordered for stable display.
    pub paths: Vec<String>,
}
impl DirectorySuggestions {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Whether this server can host embedded terminals. Standalone only; the VS Code surface owns its own terminals and never receives this. When false, the client hides terminal UI and shows `reason`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalAvailability {
    pub available: bool,
    /// Human-readable cause when unavailable (e.g. no PTY module installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl TerminalAvailability {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// A PTY-backed terminal now exists for this agent; the client may attach to GET /terminal/:agentId. Re-sent on webviewReady for every live session so a reconnecting client rebuilds its tabs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalSessionOpened {
    #[serde(rename = "agentId")]
    pub agent_id: i64,
}
impl TerminalSessionOpened {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The agent's terminal process exited; its socket is no longer attachable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalSessionClosed {
    #[serde(rename = "agentId")]
    pub agent_id: i64,
    #[serde(rename = "exitCode", default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}
impl TerminalSessionClosed {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Connection diagnostics for all agents (response to requestDiagnostics).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentDiagnostics {
    /// Per-agent diagnostic info; shape opaque to the protocol.
    pub agents: Vec<serde_json::Map<String, serde_json::Value>>,
}
impl AgentDiagnostics {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyRole {
    #[serde(rename = "director")]
    Director,
    #[serde(rename = "advisor")]
    Advisor,
    #[serde(rename = "worker")]
    Worker,
    #[serde(rename = "qa")]
    Qa,
    #[serde(rename = "judge")]
    Judge,
    #[serde(rename = "chat")]
    Chat,
}

/// omp = the session runs with the user's own OMP tools and approvals, exactly like an `omp` terminal (chat sessions only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoleProfileToolsPolicy {
    #[serde(rename = "read-only")]
    ReadOnly,
    #[serde(rename = "scoped-write")]
    ScopedWrite,
    #[serde(rename = "verification-only")]
    VerificationOnly,
    #[serde(rename = "omp")]
    Omp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleProfile {
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    #[serde(rename = "requestedModel")]
    pub requested_model: String,
    pub thinking: String,
    #[serde(rename = "workflowFingerprint")]
    pub workflow_fingerprint: String,
    /// omp = the session runs with the user's own OMP tools and approvals, exactly like an `omp` terminal (chat sessions only).
    #[serde(rename = "toolsPolicy")]
    pub tools_policy: RoleProfileToolsPolicy,
}
impl RoleProfile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationCommand {
    pub id: String,
    pub executable: String,
    pub argv: Vec<String>,
    pub cwd: String,
    #[serde(rename = "timeoutSeconds")]
    pub timeout_seconds: i64,
}
impl VerificationCommand {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationProfile {
    pub id: String,
    #[serde(rename = "criterionIds")]
    pub criterion_ids: Vec<String>,
    pub commands: Vec<VerificationCommand>,
    pub prerequisites: Vec<String>,
    #[serde(rename = "outputScopes")]
    pub output_scopes: Vec<String>,
}
impl VerificationProfile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySettings {
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "maxRetainedSessions")]
    pub max_retained_sessions: crate::ConstInt<10>,
    #[serde(rename = "maxLiveRunners")]
    pub max_live_runners: crate::ConstInt<4>,
    #[serde(rename = "maxConcurrentModelCalls")]
    pub max_concurrent_model_calls: crate::ConstInt<4>,
    #[serde(rename = "maxWorkers")]
    pub max_workers: crate::ConstInt<4>,
    #[serde(rename = "idleParkSeconds")]
    pub idle_park_seconds: crate::ConstInt<120>,
    #[serde(rename = "roleProfiles")]
    pub role_profiles: std::collections::BTreeMap<String, RoleProfile>,
    #[serde(rename = "verificationProfiles")]
    pub verification_profiles: std::collections::BTreeMap<String, VerificationProfile>,
}
impl CompanySettings {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptAttachment {
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    #[serde(rename = "byteLength")]
    pub byte_length: i64,
    pub sha256: String,
}
impl PromptAttachment {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPromptSummary {
    pub id: String,
    pub preview: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub attachments: Vec<PromptAttachment>,
    /// Session the prompt was routed to, so the board can show a prompt still being planned.
    #[serde(
        rename = "targetSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub target_session_id: Option<String>,
}
impl CompanyPromptSummary {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.preview;
            crate::limits::check_max_length("CompanyPromptSummary.preview", v, 240)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequirementKind {
    #[serde(rename = "goal")]
    Goal,
    #[serde(rename = "constraint")]
    Constraint,
    #[serde(rename = "context")]
    Context,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequirementStatus {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "clarification")]
    Clarification,
    #[serde(rename = "planned")]
    Planned,
    #[serde(rename = "satisfied")]
    Satisfied,
    #[serde(rename = "blocked")]
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    #[serde(rename = "promptId")]
    pub prompt_id: String,
    #[serde(rename = "fragmentIds")]
    pub fragment_ids: Vec<String>,
    pub text: String,
    pub kind: RequirementKind,
    pub status: RequirementStatus,
}
impl Requirement {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phase {
    pub id: String,
    pub title: String,
    pub ordinal: i64,
    #[serde(rename = "taskIds")]
    pub task_ids: Vec<String>,
    #[serde(rename = "acceptanceIds")]
    pub acceptance_ids: Vec<String>,
}
impl Phase {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReadScopeKind {
    #[serde(rename = "file")]
    File,
    #[serde(rename = "directory")]
    Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReadScopeOperationsItem {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "list")]
    List,
    #[serde(rename = "search")]
    Search,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadScope {
    pub path: String,
    pub kind: ReadScopeKind,
    pub operations: Vec<ReadScopeOperationsItem>,
}
impl ReadScope {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WriteScopeKind {
    #[serde(rename = "file")]
    File,
    #[serde(rename = "directory")]
    Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WriteScopeOperationsItem {
    #[serde(rename = "create")]
    Create,
    #[serde(rename = "modify")]
    Modify,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteScope {
    pub path: String,
    pub kind: WriteScopeKind,
    pub operations: Vec<WriteScopeOperationsItem>,
}
impl WriteScope {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskExecutionMode {
    #[serde(rename = "inline")]
    Inline,
    #[serde(rename = "subagent")]
    Subagent,
    #[serde(rename = "session")]
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskStatus {
    #[serde(rename = "planned")]
    Planned,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "waiting_input")]
    WaitingInput,
    #[serde(rename = "paused")]
    Paused,
    #[serde(rename = "verifying")]
    Verifying,
    #[serde(rename = "changes_requested")]
    ChangesRequested,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RelatedWorkspaceFileRelation {
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "changed")]
    Changed,
    #[serde(rename = "test")]
    Test,
    #[serde(rename = "config")]
    Config,
    #[serde(rename = "evidence")]
    Evidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedWorkspaceFile {
    pub path: String,
    pub relation: RelatedWorkspaceFileRelation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(
        rename = "artifactId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub artifact_id: Option<String>,
}
impl RelatedWorkspaceFile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub code: String,
    #[serde(rename = "contractId")]
    pub contract_id: String,
    #[serde(rename = "phaseId")]
    pub phase_id: String,
    pub title: String,
    #[serde(rename = "requirementIds")]
    pub requirement_ids: Vec<String>,
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<String>,
    #[serde(rename = "workstreamId")]
    pub workstream_id: String,
    #[serde(rename = "readScopes")]
    pub read_scopes: Vec<ReadScope>,
    #[serde(rename = "writeScopes")]
    pub write_scopes: Vec<WriteScope>,
    #[serde(rename = "sharedResources")]
    pub shared_resources: Vec<String>,
    pub acceptance: Vec<String>,
    #[serde(rename = "executionMode")]
    pub execution_mode: TaskExecutionMode,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub status: TaskStatus,
    #[serde(rename = "attemptIds")]
    pub attempt_ids: Vec<String>,
    #[serde(rename = "routeReason")]
    pub route_reason: String,
    #[serde(
        rename = "relatedFiles",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub related_files: Option<Vec<RelatedWorkspaceFile>>,
}
impl Task {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AcceptanceCriterionKind {
    #[serde(rename = "command")]
    Command,
    #[serde(rename = "surface")]
    Surface,
    #[serde(rename = "review")]
    Review,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptanceCriterion {
    pub id: String,
    #[serde(rename = "requirementIds")]
    pub requirement_ids: Vec<String>,
    pub description: String,
    pub kind: AcceptanceCriterionKind,
    pub required: bool,
}
impl AcceptanceCriterion {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyArchitectureReviewVerdict {
    #[serde(rename = "approve")]
    Approve,
    #[serde(rename = "changes_requested")]
    ChangesRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyArchitectureIssueSeverity {
    #[serde(rename = "P0")]
    P0,
    #[serde(rename = "P1")]
    P1,
    #[serde(rename = "P2")]
    P2,
    #[serde(rename = "P3")]
    P3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyArchitectureIssue {
    pub severity: CompanyArchitectureIssueSeverity,
    #[serde(rename = "requirementIds")]
    pub requirement_ids: Vec<String>,
    pub evidence: Vec<String>,
    pub fix: String,
}
impl CompanyArchitectureIssue {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyArchitectureReview {
    pub revision: i64,
    pub verdict: CompanyArchitectureReviewVerdict,
    pub issues: Vec<CompanyArchitectureIssue>,
    #[serde(rename = "advisorNotes")]
    pub advisor_notes: Vec<String>,
    #[serde(rename = "reviewedAt")]
    pub reviewed_at: String,
}
impl CompanyArchitectureReview {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContractStatus {
    #[serde(rename = "draft")]
    Draft,
    #[serde(rename = "clarifying")]
    Clarifying,
    #[serde(rename = "architecture_review")]
    ArchitectureReview,
    #[serde(rename = "awaiting_approval")]
    AwaitingApproval,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(rename = "cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub id: String,
    pub code: String,
    pub revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "promptIds")]
    pub prompt_ids: Vec<String>,
    pub requirements: Vec<Requirement>,
    pub phases: Vec<Phase>,
    pub tasks: Vec<Task>,
    pub assumptions: Vec<String>,
    pub decisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risks: Option<Vec<String>>,
    pub acceptance: Vec<AcceptanceCriterion>,
    #[serde(
        rename = "architectureReviews",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub architecture_reviews: Option<Vec<CompanyArchitectureReview>>,
    #[serde(
        rename = "relatedFiles",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub related_files: Option<Vec<RelatedWorkspaceFile>>,
    pub status: ContractStatus,
}
impl Contract {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionTodoTaskStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "in_progress")]
    InProgress,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "abandoned")]
    Abandoned,
    #[serde(rename = "blocked")]
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionTodoTask {
    pub content: String,
    pub status: CompanySessionTodoTaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<String>,
}
impl CompanySessionTodoTask {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.content;
            crate::limits::check_max_length("CompanySessionTodoTask.content", v, 400)?;
        }
        if let Some(v) = &self.blocker {
            crate::limits::check_max_length("CompanySessionTodoTask.blocker", v, 400)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionTodoPhase {
    pub name: String,
    pub tasks: Vec<CompanySessionTodoTask>,
}
impl CompanySessionTodoPhase {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.name;
            crate::limits::check_max_length("CompanySessionTodoPhase.name", v, 200)?;
        }
        {
            let v = &self.tasks;
            crate::limits::check_max_items("CompanySessionTodoPhase.tasks", v.len(), 200)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionTodo {
    pub phases: Vec<CompanySessionTodoPhase>,
}
impl CompanySessionTodo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.phases;
            crate::limits::check_max_items("CompanySessionTodo.phases", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionSubagentStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "aborted")]
    Aborted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionSubagent {
    pub id: String,
    pub agent: String,
    pub status: CompanySessionSubagentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(
        rename = "currentTool",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub current_tool: Option<String>,
    pub tokens: f64,
    #[serde(
        rename = "contextTokens",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub context_tokens: Option<f64>,
    #[serde(
        rename = "contextWindow",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub context_window: Option<f64>,
    #[serde(rename = "costUsd", default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(rename = "durationMs")]
    pub duration_ms: f64,
    #[serde(
        rename = "completionPercent",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub completion_percent: Option<f64>,
}
impl CompanySessionSubagent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.id;
            crate::limits::check_max_length("CompanySessionSubagent.id", v, 200)?;
        }
        {
            let v = &self.agent;
            crate::limits::check_max_length("CompanySessionSubagent.agent", v, 80)?;
        }
        if let Some(v) = &self.task {
            crate::limits::check_max_length("CompanySessionSubagent.task", v, 400)?;
        }
        if let Some(v) = &self.current_tool {
            crate::limits::check_max_length("CompanySessionSubagent.currentTool", v, 80)?;
        }
        if let Some(v) = &self.completion_percent {
            crate::limits::check_max_num("CompanySessionSubagent.completionPercent", *v, 100.0)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionInsight {
    #[serde(rename = "observedAt")]
    pub observed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo: Option<CompanySessionTodo>,
    #[serde(rename = "planMode")]
    pub plan_mode: String,
    pub subagents: Vec<CompanySessionSubagent>,
}
impl CompanySessionInsight {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.todo {
            v.validate()?;
        }
        {
            let v = &self.plan_mode;
            crate::limits::check_max_length("CompanySessionInsight.planMode", v, 64)?;
        }
        {
            let v = &self.subagents;
            crate::limits::check_max_items("CompanySessionInsight.subagents", v.len(), 40)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    /// Folder the session's omp process runs in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    #[serde(rename = "requestedModel")]
    pub requested_model: String,
    #[serde(
        rename = "effectiveModel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub effective_model: Option<String>,
    #[serde(rename = "agentId", default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<i64>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub status: String,
    #[serde(
        rename = "activeTaskId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub active_task_id: Option<String>,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: String,
    #[serde(
        rename = "contextSnapshot",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub context_snapshot: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insight: Option<CompanySessionInsight>,
}
impl CompanySessionSummary {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.cwd {
            crate::limits::check_max_length("CompanySessionSummary.cwd", v, 4096)?;
        }
        if let Some(v) = &self.insight {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuestionKind {
    #[serde(rename = "clarification")]
    Clarification,
    #[serde(rename = "technical_choice")]
    TechnicalChoice,
    #[serde(rename = "approval")]
    Approval,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}
impl QuestionOption {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionPrompt {
    pub id: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi: Option<bool>,
}
impl QuestionPrompt {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuestionStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "answered")]
    Answered,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "expired")]
    Expired,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "taskId", default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(
        rename = "nativeToolCallId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub native_tool_call_id: Option<String>,
    pub kind: QuestionKind,
    pub title: String,
    pub questions: Vec<QuestionPrompt>,
    #[serde(
        rename = "actionDigest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub action_digest: Option<String>,
    pub status: QuestionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(
        rename = "resolvedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub resolved_at: Option<String>,
}
impl Question {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaWindow {
    /// The limit id OMP reports, e.g. `anthropic:5h`. Stable across reads.
    pub id: String,
    pub label: String,
    /// The window's own label (e.g. `5 Hour`), when OMP names one.
    #[serde(
        rename = "windowLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub window_label: Option<String>,
    #[serde(
        rename = "durationMs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub duration_ms: Option<i64>,
    /// True for a limit every model of the account shares. Absent when OMP does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<bool>,
    /// The model tier a per-model limit applies to, e.g. `fable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<f64>,
    /// Used over limit as OMP reports it. May exceed 1 when the limit is overrun.
    #[serde(
        rename = "usedFraction",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub used_fraction: Option<f64>,
    #[serde(rename = "resetAt", default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<String>,
    /// The provider's own unit (percent, credits, tokens), never normalised.
    #[serde(rename = "reportedUnit")]
    pub reported_unit: String,
    /// OMP's status for the window (ok, warning, exhausted). Absent when OMP reports none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}
impl QuotaWindow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuotaSnapshotStatus {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "unauthenticated")]
    Unauthenticated,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "stale")]
    Stale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaSnapshot {
    pub provider: String,
    /// OMP's redacted account id. One provider can hold several accounts, so snapshots are keyed by provider and account.
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(
        rename = "accountLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub account_label: Option<String>,
    /// Why the snapshot carries no windows (no usage endpoint, disabled credential). Redacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub windows: Vec<QuotaWindow>,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: String,
    pub status: QuotaSnapshotStatus,
}
impl QuotaSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyDiagnostics {
    #[serde(rename = "liveRunners")]
    pub live_runners: i64,
    #[serde(rename = "modelLeases")]
    pub model_leases: i64,
    #[serde(rename = "nativeJobs")]
    pub native_jobs: i64,
    #[serde(rename = "queuedTasks")]
    pub queued_tasks: i64,
    #[serde(rename = "pendingQuestions")]
    pub pending_questions: i64,
    #[serde(rename = "retainedSessions")]
    pub retained_sessions: i64,
    #[serde(rename = "archivedSessions")]
    pub archived_sessions: i64,
    #[serde(rename = "terminalBufferedBytes")]
    pub terminal_buffered_bytes: i64,
    #[serde(rename = "ownedHandleCount")]
    pub owned_handle_count: i64,
    #[serde(
        rename = "ownedRssBytes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub owned_rss_bytes: Option<i64>,
    #[serde(rename = "measuredAt")]
    pub measured_at: String,
}
impl CompanyDiagnostics {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttemptStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "passed")]
    Passed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "interrupted")]
    Interrupted,
    #[serde(rename = "blocked")]
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceChangeKind {
    #[serde(rename = "create")]
    Create,
    #[serde(rename = "modify")]
    Modify,
    #[serde(rename = "delete")]
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceChange {
    pub path: String,
    pub kind: WorkspaceChangeKind,
    pub summary: String,
    #[serde(
        rename = "diffArtifactId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub diff_artifact_id: Option<String>,
}
impl WorkspaceChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub id: String,
    #[serde(rename = "taskId")]
    pub task_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "endedAt", default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub status: AttemptStatus,
    pub changes: Vec<WorkspaceChange>,
    #[serde(rename = "evidenceIds")]
    pub evidence_ids: Vec<String>,
    #[serde(rename = "qaVerdict", default, skip_serializing_if = "Option::is_none")]
    pub qa_verdict: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(
        rename = "judgeVerdict",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub judge_verdict: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
impl Attempt {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationEvidence {
    pub id: String,
    pub command: VerificationCommand,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "endedAt")]
    pub ended_at: String,
    #[serde(rename = "exitCode", default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    #[serde(
        rename = "stdoutArtifactId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub stdout_artifact_id: Option<String>,
    #[serde(
        rename = "stderrArtifactId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub stderr_artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prerequisites: Option<Vec<String>>,
    #[serde(rename = "criterionIds")]
    pub criterion_ids: Vec<String>,
}
impl VerificationEvidence {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementResult {
    #[serde(rename = "requirementId")]
    pub requirement_id: String,
    #[serde(rename = "taskIds")]
    pub task_ids: Vec<String>,
    #[serde(rename = "attemptIds")]
    pub attempt_ids: Vec<String>,
    #[serde(rename = "evidenceIds")]
    pub evidence_ids: Vec<String>,
    pub result: String,
}
impl RequirementResult {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageRecordSource {
    #[serde(rename = "provider")]
    Provider,
    #[serde(rename = "native_session")]
    NativeSession,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageProvenance {
    #[serde(rename = "own_turn")]
    OwnTurn,
    #[serde(rename = "native_child")]
    NativeChild,
    #[serde(rename = "child_aggregate")]
    ChildAggregate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageRecord {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "nativeSessionId")]
    pub native_session_id: String,
    #[serde(rename = "nativeEntryId")]
    pub native_entry_id: String,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    pub model: String,
    pub provider: String,
    pub purpose: String,
    pub input: i64,
    pub output: i64,
    #[serde(rename = "cacheRead")]
    pub cache_read: i64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: i64,
    #[serde(rename = "costUsd", default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    pub timestamp: String,
    pub source: UsageRecordSource,
    pub availability: String,
    pub provenance: UsageProvenance,
    #[serde(
        rename = "toolCallId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_call_id: Option<String>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(rename = "taskId", default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(
        rename = "contractId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub contract_id: Option<String>,
    #[serde(
        rename = "totalTokens",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub total_tokens: Option<i64>,
}
impl UsageRecord {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionLifecycleSummary {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    #[serde(rename = "requestedModel")]
    pub requested_model: String,
    #[serde(
        rename = "effectiveModel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub effective_model: Option<String>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub status: String,
}
impl SessionLifecycleSummary {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyReport {
    #[serde(rename = "contractId")]
    pub contract_id: String,
    pub revision: i64,
    pub requirements: Vec<RequirementResult>,
    #[serde(rename = "relatedChanges")]
    pub related_changes: Vec<WorkspaceChange>,
    #[serde(rename = "verificationEvidenceIds")]
    pub verification_evidence_ids: Vec<String>,
    #[serde(rename = "advisorNotes")]
    pub advisor_notes: Vec<String>,
    pub usage: Vec<UsageRecord>,
    pub sessions: Vec<SessionLifecycleSummary>,
}
impl CompanyReport {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySnapshot {
    pub revision: i64,
    pub settings: CompanySettings,
    pub prompts: Vec<CompanyPromptSummary>,
    pub contracts: Vec<Contract>,
    pub tasks: Vec<Task>,
    pub sessions: Vec<CompanySessionSummary>,
    pub questions: Vec<Question>,
    pub quotas: Vec<QuotaSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<CompanyDiagnostics>,
    /// Every attempt, so a reload keeps what each run did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts: Option<Vec<Attempt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Vec<VerificationEvidence>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports: Option<Vec<CompanyReport>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Vec<UsageRecord>>,
}
impl CompanySnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.prompts;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.sessions;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySnapshotMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub snapshot: CompanySnapshot,
    /// Folder this snapshot belongs to. Set by a server running several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanySnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.snapshot;
            v.validate()?;
        }
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanySnapshotMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyPromptPutChangeEntity {
    #[serde(rename = "prompt")]
    Prompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyPromptPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptFragment {
    pub id: String,
    pub start: i64,
    pub end: i64,
    pub ordinal: i64,
}
impl PromptFragment {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPrompt {
    pub id: String,
    #[serde(rename = "rawTextArtifactId")]
    pub raw_text_artifact_id: String,
    pub preview: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub fragments: Vec<PromptFragment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<PromptAttachment>>,
    #[serde(
        rename = "targetContractId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub target_contract_id: Option<String>,
    #[serde(
        rename = "targetSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub target_session_id: Option<String>,
    #[serde(
        rename = "routingReason",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub routing_reason: Option<String>,
}
impl CompanyPrompt {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.preview;
            crate::limits::check_max_length("CompanyPrompt.preview", v, 240)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPromptPutChange {
    pub entity: CompanyPromptPutChangeEntity,
    pub op: CompanyPromptPutChangeOp,
    pub id: String,
    pub value: CompanyPrompt,
}
impl CompanyPromptPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.value;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyContractPutChangeEntity {
    #[serde(rename = "contract")]
    Contract,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyContractPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyContractPutChange {
    pub entity: CompanyContractPutChangeEntity,
    pub op: CompanyContractPutChangeOp,
    pub id: String,
    pub value: Contract,
}
impl CompanyContractPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyTaskPutChangeEntity {
    #[serde(rename = "task")]
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyTaskPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyTaskPutChange {
    pub entity: CompanyTaskPutChangeEntity,
    pub op: CompanyTaskPutChangeOp,
    pub id: String,
    pub value: Task,
}
impl CompanyTaskPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionPutChangeEntity {
    #[serde(rename = "session")]
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionStatus {
    #[serde(rename = "parked")]
    Parked,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "busy")]
    Busy,
    #[serde(rename = "waiting_input")]
    WaitingInput,
    #[serde(rename = "pausing")]
    Pausing,
    #[serde(rename = "paused")]
    Paused,
    #[serde(rename = "stopping")]
    Stopping,
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(rename = "crashed")]
    Crashed,
    #[serde(rename = "archived")]
    Archived,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySession {
    pub id: String,
    pub code: String,
    pub name: String,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    #[serde(rename = "workstreamId")]
    pub workstream_id: String,
    #[serde(rename = "workspaceKey")]
    pub workspace_key: String,
    /// Folder the session's omp process runs in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(rename = "requestedModel")]
    pub requested_model: String,
    #[serde(
        rename = "effectiveModel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub effective_model: Option<String>,
    #[serde(
        rename = "nativeSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub native_session_id: Option<String>,
    #[serde(
        rename = "nativeSessionPath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub native_session_path: Option<String>,
    #[serde(rename = "agentId", default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<i64>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub status: CompanySessionStatus,
    #[serde(
        rename = "activeTaskId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub active_task_id: Option<String>,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: String,
    #[serde(
        rename = "contextSnapshot",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub context_snapshot: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(
        rename = "handoffArtifactId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub handoff_artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insight: Option<CompanySessionInsight>,
}
impl CompanySession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.cwd {
            crate::limits::check_max_length("CompanySession.cwd", v, 4096)?;
        }
        if let Some(v) = &self.insight {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionPutChange {
    pub entity: CompanySessionPutChangeEntity,
    pub op: CompanySessionPutChangeOp,
    pub id: String,
    pub value: CompanySession,
}
impl CompanySessionPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.value;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyQuestionPutChangeEntity {
    #[serde(rename = "question")]
    Question,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyQuestionPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyQuestionPutChange {
    pub entity: CompanyQuestionPutChangeEntity,
    pub op: CompanyQuestionPutChangeOp,
    pub id: String,
    pub value: Question,
}
impl CompanyQuestionPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyAttemptPutChangeEntity {
    #[serde(rename = "attempt")]
    Attempt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyAttemptPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyAttemptPutChange {
    pub entity: CompanyAttemptPutChangeEntity,
    pub op: CompanyAttemptPutChangeOp,
    pub id: String,
    pub value: Attempt,
}
impl CompanyAttemptPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyReportPutChangeEntity {
    #[serde(rename = "report")]
    Report,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyReportPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyReportPutChange {
    pub entity: CompanyReportPutChangeEntity,
    pub op: CompanyReportPutChangeOp,
    pub id: String,
    pub value: CompanyReport,
}
impl CompanyReportPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyEvidencePutChangeEntity {
    #[serde(rename = "evidence")]
    Evidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyEvidencePutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyEvidencePutChange {
    pub entity: CompanyEvidencePutChangeEntity,
    pub op: CompanyEvidencePutChangeOp,
    pub id: String,
    pub value: VerificationEvidence,
}
impl CompanyEvidencePutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySettingsPutChangeEntity {
    #[serde(rename = "settings")]
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySettingsPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySettingsPutChangeId {
    #[serde(rename = "settings")]
    Settings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySettingsPutChange {
    pub entity: CompanySettingsPutChangeEntity,
    pub op: CompanySettingsPutChangeOp,
    pub id: CompanySettingsPutChangeId,
    pub value: CompanySettings,
}
impl CompanySettingsPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyUsagePutChangeEntity {
    #[serde(rename = "usage")]
    Usage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyUsagePutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyUsagePutChange {
    pub entity: CompanyUsagePutChangeEntity,
    pub op: CompanyUsagePutChangeOp,
    pub id: String,
    pub value: UsageRecord,
}
impl CompanyUsagePutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyQuotaPutChangeEntity {
    #[serde(rename = "quota")]
    Quota,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyQuotaPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyQuotaPutChange {
    pub entity: CompanyQuotaPutChangeEntity,
    pub op: CompanyQuotaPutChangeOp,
    pub id: String,
    pub value: QuotaSnapshot,
}
impl CompanyQuotaPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyCountersPutChangeEntity {
    #[serde(rename = "counters")]
    Counters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyCountersPutChangeOp {
    #[serde(rename = "put")]
    Put,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyCountersPutChangeId {
    #[serde(rename = "counters")]
    Counters,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyCounters {
    pub session: i64,
    pub task: i64,
    pub contract: i64,
}
impl CompanyCounters {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyCountersPutChange {
    pub entity: CompanyCountersPutChangeEntity,
    pub op: CompanyCountersPutChangeOp,
    pub id: CompanyCountersPutChangeId,
    pub value: CompanyCounters,
}
impl CompanyCountersPutChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyRemoveChangeEntity {
    #[serde(rename = "prompt")]
    Prompt,
    #[serde(rename = "contract")]
    Contract,
    #[serde(rename = "task")]
    Task,
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "question")]
    Question,
    #[serde(rename = "attempt")]
    Attempt,
    #[serde(rename = "report")]
    Report,
    #[serde(rename = "evidence")]
    Evidence,
    #[serde(rename = "usage")]
    Usage,
    #[serde(rename = "quota")]
    Quota,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyRemoveChangeOp {
    #[serde(rename = "remove")]
    Remove,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyRemoveChange {
    pub entity: CompanyRemoveChangeEntity,
    pub op: CompanyRemoveChangeOp,
    pub id: String,
}
impl CompanyRemoveChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CompanyChange {
    CompanyPromptPutChange(CompanyPromptPutChange),
    CompanyContractPutChange(CompanyContractPutChange),
    CompanyTaskPutChange(CompanyTaskPutChange),
    CompanySessionPutChange(CompanySessionPutChange),
    CompanyQuestionPutChange(CompanyQuestionPutChange),
    CompanyAttemptPutChange(CompanyAttemptPutChange),
    CompanyReportPutChange(CompanyReportPutChange),
    CompanyEvidencePutChange(CompanyEvidencePutChange),
    CompanySettingsPutChange(CompanySettingsPutChange),
    CompanyUsagePutChange(CompanyUsagePutChange),
    CompanyQuotaPutChange(CompanyQuotaPutChange),
    CompanyCountersPutChange(CompanyCountersPutChange),
    CompanyRemoveChange(CompanyRemoveChange),
}
impl CompanyChange {
    /// Checks the schema limits; an `anyOf` value passes when any matching branch passes.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        match self {
            Self::CompanyPromptPutChange(v) => v.validate(),
            Self::CompanySessionPutChange(v) => v.validate(),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyStateChangedMessage {
    pub revision: i64,
    /// Folder whose state these changes apply to. Set by a server running several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    pub changes: Vec<CompanyChange>,
}
impl CompanyStateChangedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanyStateChangedMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.changes;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyCommandResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    #[serde(rename = "errorCode", default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
    /// The session a prompt was delivered to or opened, so the board can make it the current session.
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The work item a companyWorkItemCreate made.
    #[serde(
        rename = "workItemId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub work_item_id: Option<String>,
    /// The herdr pane a herdrWake left the session running in: a new tab's pane when the sleep had closed its own, so the board can open that pane's screen.
    #[serde(rename = "paneId", default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// The squad run a companySquadRequest started.
    #[serde(
        rename = "squadRunId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub squad_run_id: Option<String>,
    /// The folder a folder command picked or named.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyCommandResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.pane_id {
            crate::limits::check_max_length("CompanyCommandResultMessage.paneId", v, 64)?;
        }
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanyCommandResultMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemAssigneeKind {
    #[serde(rename = "herdr")]
    Herdr,
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "new-session")]
    NewSession,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

/// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemAssignee {
    pub kind: WorkItemAssigneeKind,
    #[serde(rename = "paneId", default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}
impl WorkItemAssignee {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.pane_id {
            crate::limits::check_max_length("WorkItemAssignee.paneId", v, 128)?;
        }
        Ok(())
    }
}

/// queued waits for its agent to be free. running was sent and the agent is working. needs_input means the agent is blocked on a question. review means the agent stopped after working, so the user should look. done and failed are verdicts: the user's own, or the server's when delivery failed or the agent vanished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "needs_input")]
    NeedsInput,
    #[serde(rename = "review")]
    Review,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
}

/// The isolated git worktree the squad created for this editing item, and its branch. Absent for read-only items and for items that have not started yet. The squad removes it when the item is cleaned up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemWorktree {
    pub path: String,
    pub branch: String,
}
impl WorkItemWorktree {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("WorkItemWorktree.path", v, 4096)?;
        }
        {
            let v = &self.branch;
            crate::limits::check_max_length("WorkItemWorktree.branch", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemClaudeRunMode {
    #[serde(rename = "edit")]
    Edit,
    #[serde(rename = "read")]
    Read,
}

/// The Claude Code run (claude -p) this item is in. While it runs, progress is the latest assistant text or the name of the tool it uses. interrupted: the board restarted during the run; Gửi tiếp resumes the same session in the same checkout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemClaudeRun {
    pub mode: WorkItemClaudeRunMode,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<bool>,
}
impl WorkItemClaudeRun {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.progress {
            crate::limits::check_max_length("WorkItemClaudeRun.progress", v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemAgyRunMode {
    #[serde(rename = "edit")]
    Edit,
    #[serde(rename = "read")]
    Read,
}

/// The Antigravity CLI run (agy, prompt on stdin) this item is in. While it runs, progress is its latest assistant text. interrupted means the board restarted during the run; the item can be retried in the same checkout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemAgyRun {
    pub mode: WorkItemAgyRunMode,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<bool>,
    /// The agy conversation the run opened. A follow-up continues it (`agy --conversation <id>`), so the agent keeps the task it worked on instead of getting the follow-up text alone.
    #[serde(
        rename = "conversationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_id: Option<String>,
}
impl WorkItemAgyRun {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.progress {
            crate::limits::check_max_length("WorkItemAgyRun.progress", v, 300)?;
        }
        if let Some(v) = &self.conversation_id {
            crate::limits::check_max_length("WorkItemAgyRun.conversationId", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemJudgeStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "verdict")]
    Verdict,
    #[serde(rename = "interrupted")]
    Interrupted,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemJudgeVerdict {
    #[serde(rename = "pass")]
    Pass,
    #[serde(rename = "fail")]
    Fail,
    #[serde(rename = "need_evidence")]
    NeedEvidence,
}

/// The judge's state for an item in review. running: a judge turn is in flight. waiting: the judge holds the item until its open conflicts clear. verdict: the last verdict, with its reason. interrupted: the server stopped during a turn, and Chấm lại runs it again. error: the judge turn failed; error says why, and nothing is sent to the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemJudge {
    pub status: WorkItemJudgeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<WorkItemJudgeVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Judge-driven follow-ups sent so far. At most 2.
    #[serde(rename = "followUps")]
    pub follow_ups: i64,
}
impl WorkItemJudge {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.reason {
            crate::limits::check_max_length("WorkItemJudge.reason", v, 2000)?;
        }
        if let Some(v) = &self.error {
            crate::limits::check_max_length("WorkItemJudge.error", v, 300)?;
        }
        {
            let v = &self.follow_ups;
            crate::limits::check_max_int("WorkItemJudge.followUps", *v, 2)?;
        }
        Ok(())
    }
}

/// Open overlaps the ledger reports for this item's checkout: the #n of each other open item it overlaps, and whether it overlaps the main checkout's dirty files. Empty means none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemConflicts {
    pub sequences: Vec<i64>,
    pub main: bool,
}
impl WorkItemConflicts {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.sequences;
            crate::limits::check_max_items("WorkItemConflicts.sequences", v.len(), 20)?;
        }
        Ok(())
    }
}

/// How far the item's branch has travelled. uncommitted = the worktree holds changes not committed; no_commits = nothing committed beyond origin/main; branch = committed on the branch only; staging = its content is in origin/staging; main = its content is in origin/main.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemDeliveryStage {
    #[serde(rename = "uncommitted")]
    Uncommitted,
    #[serde(rename = "no_commits")]
    NoCommits,
    #[serde(rename = "branch")]
    Branch,
    #[serde(rename = "staging")]
    Staging,
    #[serde(rename = "main")]
    Main,
}

/// Where the item's branch stands against origin/main and origin/staging, checked from git (content comparison, so a squash merge counts). nextStep names what is missing and the command that fixes it, for the user and for CLI agents alike.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemDelivery {
    /// When origin was last fetched successfully for this repo; the comparison used those refs. An old time means the fetch keeps failing.
    #[serde(rename = "checkedAt")]
    pub checked_at: String,
    pub branch: String,
    /// How far the item's branch has travelled. uncommitted = the worktree holds changes not committed; no_commits = nothing committed beyond origin/main; branch = committed on the branch only; staging = its content is in origin/staging; main = its content is in origin/main.
    pub stage: WorkItemDeliveryStage,
    /// Files changed in the worktree and not committed; 0 when the worktree is gone.
    #[serde(rename = "dirtyFiles")]
    pub dirty_files: i64,
    /// Commits on the branch that origin/main does not hold by hash.
    #[serde(rename = "commitsAhead")]
    pub commits_ahead: i64,
    /// Whether the branch's content is in origin/staging; null when the repo has no staging branch.
    #[serde(rename = "inStaging", deserialize_with = "Option::deserialize")]
    pub in_staging: Option<bool>,
    #[serde(rename = "inMain")]
    pub in_main: bool,
    #[serde(rename = "nextStep")]
    pub next_step: String,
}
impl WorkItemDelivery {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.branch;
            crate::limits::check_max_length("WorkItemDelivery.branch", v, 256)?;
        }
        {
            let v = &self.next_step;
            crate::limits::check_max_length("WorkItemDelivery.nextStep", v, 600)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemCloudState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "finished")]
    Finished,
    #[serde(rename = "waiting_clean")]
    WaitingClean,
    #[serde(rename = "diverged")]
    Diverged,
    #[serde(rename = "pulled")]
    Pulled,
    #[serde(rename = "no_changes")]
    NoChanges,
    #[serde(rename = "closed")]
    Closed,
}

/// The cloud handoff Issue and its current tracked state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemCloud {
    pub issue: i64,
    pub url: String,
    pub branch: String,
    pub repo: String,
    pub state: WorkItemCloudState,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "logUrl", default, skip_serializing_if = "Option::is_none")]
    pub log_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl WorkItemCloud {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.branch;
            crate::limits::check_max_length("WorkItemCloud.branch", v, 256)?;
        }
        {
            let v = &self.repo;
            crate::limits::check_max_length("WorkItemCloud.repo", v, 4096)?;
        }
        if let Some(v) = &self.summary {
            crate::limits::check_max_length("WorkItemCloud.summary", v, 300)?;
        }
        if let Some(v) = &self.reason {
            crate::limits::check_max_length("WorkItemCloud.reason", v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemBlockerKind {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "dependency")]
    Dependency,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "capacity")]
    Capacity,
    #[serde(rename = "area")]
    Area,
    #[serde(rename = "no_member")]
    NoMember,
    #[serde(rename = "busy_checkout")]
    BusyCheckout,
    #[serde(rename = "pool_full")]
    PoolFull,
    #[serde(rename = "repo_full")]
    RepoFull,
    #[serde(rename = "worktree")]
    Worktree,
    #[serde(rename = "disk_full")]
    DiskFull,
}

/// Why a queued item is not sent yet, shown as a chip. agent: its agent is busy. dependency: a dependency is not done yet. failed: a dependency failed or was removed. capacity: the folder has no free slot; running and limit give the count. area: a running item holds an area or checkout this one needs; sequence is that item's #n and area names it. no_member: no free agent in the item's repo, and the squad cannot open one; the reason sentence says why. busy_checkout: an agent outside the work items is working in the checkout this item needs; area names the checkout. pool_full: the omp runner pool has no free slot; the item retries on its own. repo_full: the repo has reached its running-item limit; running and limit give the count and area names the repo. worktree: the squad could not create the isolated worktree for this item; detail says why. disk_full: free disk space is below the worktree threshold; detail gives the drive and amounts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemBlocker {
    pub kind: WorkItemBlockerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
impl WorkItemBlocker {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.area {
            crate::limits::check_max_length("WorkItemBlocker.area", v, 300)?;
        }
        if let Some(v) = &self.detail {
            crate::limits::check_max_length("WorkItemBlocker.detail", v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemEventKind {
    #[serde(rename = "created")]
    Created,
    #[serde(rename = "assigned")]
    Assigned,
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "dispatched")]
    Dispatched,
    #[serde(rename = "followed_up")]
    FollowedUp,
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "note")]
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemEvent {
    pub at: String,
    pub kind: WorkItemEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
impl WorkItemEvent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.message {
            crate::limits::check_max_length("WorkItemEvent.message", v, 2000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItem {
    pub id: String,
    pub text: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub assignee: WorkItemAssignee,
    /// queued waits for its agent to be free. running was sent and the agent is working. needs_input means the agent is blocked on a question. review means the agent stopped after working, so the user should look. done and failed are verdicts: the user's own, or the server's when delivery failed or the agent vanished.
    pub status: WorkItemStatus,
    /// Creation order in this folder. Queued items for one agent are sent in this order.
    pub sequence: i64,
    /// Why the item waits, needs input, or failed, as one Vietnamese sentence the board shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The last lines of the agent's screen when it stopped, so the user can check the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// P0 is the most urgent, P3 the least. A queued item for one agent is sent by priority first, then by creation order.
    pub priority: i64,
    /// What done looks like. The agent gets it after the text, as a last line starting with "Xong khi", and the card shows it apart from the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// Items this one waits for, by id in this folder. It is sent only once every one of them is done.
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<String>,
    /// Canonical path of the repo or checkout the item works in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// Code areas this item edits, lowercase, such as web:src/app. Two running items may not share an area. Read-only agents take none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
    /// Name of the omp subagent that does the item, such as task, reviewer, or a custom agent. Absent means the default worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The isolated git worktree the squad created for this editing item, and its branch. Absent for read-only items and for items that have not started yet. The squad removes it when the item is cleaned up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorkItemWorktree>,
    /// The Claude Code run (claude -p) this item is in. While it runs, progress is the latest assistant text or the name of the tool it uses. interrupted: the board restarted during the run; Gửi tiếp resumes the same session in the same checkout.
    #[serde(rename = "claudeRun", default, skip_serializing_if = "Option::is_none")]
    pub claude_run: Option<WorkItemClaudeRun>,
    /// The Antigravity CLI run (agy, prompt on stdin) this item is in. While it runs, progress is its latest assistant text. interrupted means the board restarted during the run; the item can be retried in the same checkout.
    #[serde(rename = "agyRun", default, skip_serializing_if = "Option::is_none")]
    pub agy_run: Option<WorkItemAgyRun>,
    /// The judge's state for an item in review. running: a judge turn is in flight. waiting: the judge holds the item until its open conflicts clear. verdict: the last verdict, with its reason. interrupted: the server stopped during a turn, and Chấm lại runs it again. error: the judge turn failed; error says why, and nothing is sent to the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<WorkItemJudge>,
    /// Open overlaps the ledger reports for this item's checkout: the #n of each other open item it overlaps, and whether it overlaps the main checkout's dirty files. Empty means none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<WorkItemConflicts>,
    /// True once Dọn worktree removed this item's worktree. Absent otherwise.
    #[serde(
        rename = "worktreeRemoved",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_removed: Option<bool>,
    /// Where the item's branch stands against origin/main and origin/staging, checked from git (content comparison, so a squash merge counts). nextStep names what is missing and the command that fixes it, for the user and for CLI agents alike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<WorkItemDelivery>,
    /// The cloud handoff Issue and its current tracked state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<WorkItemCloud>,
    /// Why a queued item is not sent yet, shown as a chip. agent: its agent is busy. dependency: a dependency is not done yet. failed: a dependency failed or was removed. capacity: the folder has no free slot; running and limit give the count. area: a running item holds an area or checkout this one needs; sequence is that item's #n and area names it. no_member: no free agent in the item's repo, and the squad cannot open one; the reason sentence says why. busy_checkout: an agent outside the work items is working in the checkout this item needs; area names the checkout. pool_full: the omp runner pool has no free slot; the item retries on its own. repo_full: the repo has reached its running-item limit; running and limit give the count and area names the repo. worktree: the squad could not create the isolated worktree for this item; detail says why. disk_full: free disk space is below the worktree threshold; detail gives the drive and amounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<WorkItemBlocker>,
    /// The squad proposal whose approval created this item. Absent for items the user made by hand.
    #[serde(
        rename = "squadRunId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub squad_run_id: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
    #[serde(
        rename = "dispatchedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dispatched_at: Option<String>,
    pub history: Vec<WorkItemEvent>,
}
impl WorkItem {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.assignee;
            v.validate()?;
        }
        if let Some(v) = &self.reason {
            crate::limits::check_max_length("WorkItem.reason", v, 2000)?;
        }
        if let Some(v) = &self.result {
            crate::limits::check_max_length("WorkItem.result", v, 8192)?;
        }
        {
            let v = &self.priority;
            crate::limits::check_max_int("WorkItem.priority", *v, 3)?;
        }
        if let Some(v) = &self.acceptance {
            crate::limits::check_max_length("WorkItem.acceptance", v, 1000)?;
        }
        {
            let v = &self.depends_on;
            crate::limits::check_max_items("WorkItem.dependsOn", v.len(), 10)?;
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("WorkItem.repo", v, 4096)?;
        }
        if let Some(v) = &self.areas {
            crate::limits::check_max_items("WorkItem.areas", v.len(), 8)?;
            for v in v {
                crate::limits::check_max_length("WorkItem.areas[]", v, 120)?;
            }
        }
        if let Some(v) = &self.agent {
            crate::limits::check_max_length("WorkItem.agent", v, 64)?;
        }
        if let Some(v) = &self.worktree {
            v.validate()?;
        }
        if let Some(v) = &self.claude_run {
            v.validate()?;
        }
        if let Some(v) = &self.agy_run {
            v.validate()?;
        }
        if let Some(v) = &self.judge {
            v.validate()?;
        }
        if let Some(v) = &self.conflicts {
            v.validate()?;
        }
        if let Some(v) = &self.delivery {
            v.validate()?;
        }
        if let Some(v) = &self.cloud {
            v.validate()?;
        }
        if let Some(v) = &self.blocker {
            v.validate()?;
        }
        {
            let v = &self.history;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemCloudIssueState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "finished")]
    Finished,
}

/// An open [Handoff] Issue not linked to a work item on this board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItemCloudIssue {
    pub issue: i64,
    pub title: String,
    pub url: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub state: WorkItemCloudIssueState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}
impl WorkItemCloudIssue {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.title;
            crate::limits::check_max_length("WorkItemCloudIssue.title", v, 256)?;
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("WorkItemCloudIssue.repo", v, 256)?;
        }
        Ok(())
    }
}

/// A user-written note on what one herdr pane or omp session is for. Phase 2 reads these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRole {
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub agent: WorkItemAssignee,
    pub description: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}
impl AgentRole {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.agent;
            v.validate()?;
        }
        {
            let v = &self.description;
            crate::limits::check_max_length("AgentRole.description", v, 1000)?;
        }
        Ok(())
    }
}

/// CLI used for squad leader turns. Defaults to omp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadSettingsEngineLeader {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

/// CLI used for squad judge turns. Defaults to omp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadSettingsEngineJudge {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

/// CLI preferred for automatic worker runs when a suitable idle omp agent is unavailable. Defaults to omp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadSettingsEngineWorker {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

/// Permission mode of an editing Claude Code run. auto lets the classifier approve safe actions and block risky ones; acceptEdits approves file edits only. Read-only runs always plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadSettingsClaudePermission {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "acceptEdits")]
    AcceptEdits,
}

/// Per-folder limits and CLI choices for the squad scheduler. maxParallel caps running work items in the folder. maxPerRepo caps running work items in one repo. maxSquadSessions caps the omp sessions the squad opens. minFreeRamGb is the free memory needed before opening one. minFreeDiskGb is the free space needed before creating a worktree. engineLeader, engineJudge, and engineWorker select a CLI independently for leader, judge, and automatic worker runs. All three default to omp. autoJudge is read by the judge in a later phase. autoApproveNext approves a leader's proposal by itself, the first one of a run included, when it has no completeness warning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadSettings {
    #[serde(rename = "maxParallel")]
    pub max_parallel: i64,
    #[serde(rename = "maxSquadSessions")]
    pub max_squad_sessions: i64,
    #[serde(
        rename = "maxPerRepo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_per_repo: Option<i64>,
    #[serde(rename = "minFreeRamGb")]
    pub min_free_ram_gb: f64,
    #[serde(
        rename = "minFreeDiskGb",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub min_free_disk_gb: Option<f64>,
    #[serde(rename = "autoJudge")]
    pub auto_judge: bool,
    #[serde(rename = "autoApproveNext")]
    pub auto_approve_next: bool,
    /// Mỗi repo một phiên, không chấm từng thẻ, hỏi người dùng một lần khi xong.
    #[serde(rename = "compactSquad")]
    pub compact_squad: bool,
    /// CLI used for squad leader turns. Defaults to omp.
    #[serde(rename = "engineLeader")]
    pub engine_leader: SquadSettingsEngineLeader,
    /// CLI used for squad judge turns. Defaults to omp.
    #[serde(rename = "engineJudge")]
    pub engine_judge: SquadSettingsEngineJudge,
    /// CLI preferred for automatic worker runs when a suitable idle omp agent is unavailable. Defaults to omp.
    #[serde(rename = "engineWorker")]
    pub engine_worker: SquadSettingsEngineWorker,
    #[serde(rename = "claudeModelLeader")]
    pub claude_model_leader: String,
    #[serde(rename = "claudeModelJudge")]
    pub claude_model_judge: String,
    #[serde(rename = "maxClaudeRuns")]
    pub max_claude_runs: i64,
    /// Maximum number of concurrent Antigravity CLI worker runs.
    #[serde(rename = "maxAgyRuns")]
    pub max_agy_runs: i64,
    #[serde(rename = "claudeMaxTurns")]
    pub claude_max_turns: i64,
    #[serde(rename = "claudeMaxBudgetUsd")]
    pub claude_max_budget_usd: f64,
    /// Permission mode of an editing Claude Code run. auto lets the classifier approve safe actions and block risky ones; acceptEdits approves file edits only. Read-only runs always plan.
    #[serde(rename = "claudePermission")]
    pub claude_permission: SquadSettingsClaudePermission,
    /// Tool patterns an editing Claude Code run may use without asking, passed as --allowedTools, such as Bash(git status*). Read-only runs get none.
    #[serde(rename = "claudeAllowedTools")]
    pub claude_allowed_tools: Vec<String>,
    /// Names of the MCP servers a Claude Code worker run loads, copied from the user's Claude config. Every other server is left out of the run. Empty by default, so a worker run loads no MCP server.
    #[serde(rename = "claudeWorkerMcp")]
    pub claude_worker_mcp: Vec<String>,
}
impl SquadSettings {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.max_parallel;
            crate::limits::check_max_int("SquadSettings.maxParallel", *v, 24)?;
        }
        {
            let v = &self.max_squad_sessions;
            crate::limits::check_max_int("SquadSettings.maxSquadSessions", *v, 24)?;
        }
        if let Some(v) = &self.max_per_repo {
            crate::limits::check_max_int("SquadSettings.maxPerRepo", *v, 8)?;
        }
        {
            let v = &self.min_free_ram_gb;
            crate::limits::check_max_num("SquadSettings.minFreeRamGb", *v, 256.0)?;
        }
        if let Some(v) = &self.min_free_disk_gb {
            crate::limits::check_max_num("SquadSettings.minFreeDiskGb", *v, 500.0)?;
        }
        {
            let v = &self.claude_model_leader;
            crate::limits::check_max_length("SquadSettings.claudeModelLeader", v, 64)?;
        }
        {
            let v = &self.claude_model_judge;
            crate::limits::check_max_length("SquadSettings.claudeModelJudge", v, 64)?;
        }
        {
            let v = &self.max_claude_runs;
            crate::limits::check_max_int("SquadSettings.maxClaudeRuns", *v, 4)?;
        }
        {
            let v = &self.max_agy_runs;
            crate::limits::check_max_int("SquadSettings.maxAgyRuns", *v, 4)?;
        }
        {
            let v = &self.claude_max_turns;
            crate::limits::check_max_int("SquadSettings.claudeMaxTurns", *v, 200)?;
        }
        {
            let v = &self.claude_max_budget_usd;
            crate::limits::check_max_num("SquadSettings.claudeMaxBudgetUsd", *v, 50.0)?;
        }
        {
            let v = &self.claude_allowed_tools;
            crate::limits::check_max_items("SquadSettings.claudeAllowedTools", v.len(), 32)?;
            for v in v {
                crate::limits::check_max_length("SquadSettings.claudeAllowedTools[]", v, 120)?;
            }
        }
        {
            let v = &self.claude_worker_mcp;
            crate::limits::check_max_items("SquadSettings.claudeWorkerMcp", v.len(), 32)?;
            for v in v {
                crate::limits::check_max_length("SquadSettings.claudeWorkerMcp[]", v, 64)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClaudeCodeStatusState {
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "signed_out")]
    SignedOut,
    #[serde(rename = "signed_in")]
    SignedIn,
}

/// The Claude Code CLI on this machine, as the board last checked it with claude auth status. unknown: not checked yet. missing: the claude command is not on PATH. signed_out: installed but not logged in. signed_in: logged in through a Claude subscription. The check never reads or shows credentials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeCodeStatus {
    pub state: ClaudeCodeStatusState,
    #[serde(rename = "checkedAt", default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
}
impl ClaudeCodeStatus {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OmpAgentInfoSource {
    #[serde(rename = "bundled")]
    Bundled,
    #[serde(rename = "user")]
    User,
    #[serde(rename = "project")]
    Project,
}

/// An omp subagent a work item can name. A readOnly agent takes no area or checkout locks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OmpAgentInfo {
    pub name: String,
    pub description: String,
    #[serde(rename = "readOnly")]
    pub read_only: bool,
    pub source: OmpAgentInfoSource,
}
impl OmpAgentInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.name;
            crate::limits::check_max_length("OmpAgentInfo.name", v, 64)?;
        }
        {
            let v = &self.description;
            crate::limits::check_max_length("OmpAgentInfo.description", v, 1000)?;
        }
        Ok(())
    }
}

/// One folder's work items and agent role notes, sent in full after every change to them and in answer to a snapshot request. A message replaces the folder's earlier one when its revision is newer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemsMessage {
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub revision: i64,
    pub items: Vec<WorkItem>,
    /// Open [Handoff] Issues on the orchestrator that no item on this board holds. Absent from boards that do not read them.
    #[serde(
        rename = "cloudIssues",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub cloud_issues: Option<Vec<WorkItemCloudIssue>>,
    pub roles: Vec<AgentRole>,
    /// Per-folder limits and CLI choices for the squad scheduler. maxParallel caps running work items in the folder. maxPerRepo caps running work items in one repo. maxSquadSessions caps the omp sessions the squad opens. minFreeRamGb is the free memory needed before opening one. minFreeDiskGb is the free space needed before creating a worktree. engineLeader, engineJudge, and engineWorker select a CLI independently for leader, judge, and automatic worker runs. All three default to omp. autoJudge is read by the judge in a later phase. autoApproveNext approves a leader's proposal by itself, the first one of a run included, when it has no completeness warning.
    pub settings: SquadSettings,
    /// The Claude Code CLI on this machine, as the board last checked it with claude auth status. unknown: not checked yet. missing: the claude command is not on PATH. signed_out: installed but not logged in. signed_in: logged in through a Claude subscription. The check never reads or shows credentials.
    #[serde(
        rename = "claudeStatus",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_status: Option<ClaudeCodeStatus>,
    /// Names of the MCP servers the user's Claude config defines at the top level and for this folder's paths. The squad settings list them as chips. Names only: server entries never leave the server.
    #[serde(rename = "claudeMcpServers")]
    pub claude_mcp_servers: Vec<String>,
    /// Squad-opened omp sessions the squad parked for being idle. The board shows a parked badge on each.
    #[serde(
        rename = "parkedSessionIds",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub parked_session_ids: Option<Vec<String>>,
    /// Git repos and worktrees under the folder, as canonical paths, for the Repo choice.
    pub repos: Vec<String>,
    pub agents: Vec<OmpAgentInfo>,
}
impl CompanyWorkItemsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemsMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.items;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.cloud_issues {
            crate::limits::check_max_items("CompanyWorkItemsMessage.cloudIssues", v.len(), 100)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.roles;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.settings;
            v.validate()?;
        }
        {
            let v = &self.claude_mcp_servers;
            crate::limits::check_max_items(
                "CompanyWorkItemsMessage.claudeMcpServers",
                v.len(),
                200,
            )?;
            for v in v {
                crate::limits::check_max_length(
                    "CompanyWorkItemsMessage.claudeMcpServers[]",
                    v,
                    64,
                )?;
            }
        }
        if let Some(v) = &self.parked_session_ids {
            crate::limits::check_max_items(
                "CompanyWorkItemsMessage.parkedSessionIds",
                v.len(),
                200,
            )?;
            for v in v {
                crate::limits::check_max_length(
                    "CompanyWorkItemsMessage.parkedSessionIds[]",
                    v,
                    4096,
                )?;
            }
        }
        {
            let v = &self.repos;
            crate::limits::check_max_items("CompanyWorkItemsMessage.repos", v.len(), 200)?;
            for v in v {
                crate::limits::check_max_length("CompanyWorkItemsMessage.repos[]", v, 4096)?;
            }
        }
        {
            let v = &self.agents;
            crate::limits::check_max_items("CompanyWorkItemsMessage.agents", v.len(), 200)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// planning: the leader turn is in flight. proposed: a proposal waits for the user to approve or dismiss it. working: approved items are out and the leader waits for their results. done: the leader says the squad is finished. dismissed: the user dropped the proposal. failed: the last leader turn gave no usable reply, and Thử lại runs it again. stopped: the run reached its turn cap and sends nothing more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadRunStatus {
    #[serde(rename = "planning")]
    Planning,
    #[serde(rename = "proposed")]
    Proposed,
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "dismissed")]
    Dismissed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "stopped")]
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadDependencyKind {
    #[serde(rename = "row")]
    Row,
    #[serde(rename = "item")]
    Item,
}

/// One thing a row waits for. kind row names another row of the same proposal by its 0-based index in rows; kind item names an open work item of the folder by its sequence (#n).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadDependency {
    pub kind: SquadDependencyKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<i64>,
}
impl SquadDependency {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.row {
            crate::limits::check_max_int("SquadDependency.row", *v, 7)?;
        }
        Ok(())
    }
}

/// One proposed assignment as the leader wrote it. reason says why the leader chose this assignee.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadRow {
    pub text: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub assignee: WorkItemAssignee,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// P0 is the most urgent, P3 the least. A queued item for one agent is sent by priority first, then by creation order.
    pub priority: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// What this row waits for. Row indexes are 0-based positions in this proposal. Items are their #n.
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<SquadDependency>,
    /// Canonical path of the repo or checkout the row works in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// Name of the omp subagent that does the row, such as scout, task, or reviewer. Absent means the default worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Code areas the row edits, lowercase, such as web:src/app. Read-only agents take none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
}
impl SquadRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.assignee;
            v.validate()?;
        }
        if let Some(v) = &self.reason {
            crate::limits::check_max_length("SquadRow.reason", v, 500)?;
        }
        {
            let v = &self.priority;
            crate::limits::check_max_int("SquadRow.priority", *v, 3)?;
        }
        if let Some(v) = &self.acceptance {
            crate::limits::check_max_length("SquadRow.acceptance", v, 1000)?;
        }
        {
            let v = &self.depends_on;
            crate::limits::check_max_items("SquadRow.dependsOn", v.len(), 10)?;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("SquadRow.repo", v, 4096)?;
        }
        if let Some(v) = &self.agent {
            crate::limits::check_max_length("SquadRow.agent", v, 64)?;
        }
        if let Some(v) = &self.areas {
            crate::limits::check_max_items("SquadRow.areas", v.len(), 8)?;
            for v in v {
                crate::limits::check_max_length("SquadRow.areas[]", v, 120)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadProposalStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "dismissed")]
    Dismissed,
}

/// One leader reply that assigns work. id is the squadRunId that the approved items carry. rows is what the leader proposed, before any edit by the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadProposal {
    pub id: String,
    pub turn: i64,
    pub note: String,
    pub rows: Vec<SquadRow>,
    /// Completeness notes the server reads from the rows: a missing review, a missing security review, or a missing acceptance. They show as chips on the proposal and never block approval.
    pub warnings: Vec<String>,
    pub status: SquadProposalStatus,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}
impl SquadProposal {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.note;
            crate::limits::check_max_length("SquadProposal.note", v, 2000)?;
        }
        {
            let v = &self.rows;
            crate::limits::check_max_items("SquadProposal.rows", v.len(), 8)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.warnings;
            crate::limits::check_max_items("SquadProposal.warnings", v.len(), 20)?;
            for v in v {
                crate::limits::check_max_length("SquadProposal.warnings[]", v, 300)?;
            }
        }
        Ok(())
    }
}

/// Work items the run's approved proposals created, and how many of them are done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadProgress {
    pub done: i64,
    pub total: i64,
}
impl SquadProgress {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadEventKind {
    #[serde(rename = "request")]
    Request,
    #[serde(rename = "turn")]
    Turn,
    #[serde(rename = "proposal")]
    Proposal,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "review")]
    Review,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "dismissed")]
    Dismissed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "stopped")]
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadEvent {
    pub at: String,
    pub kind: SquadEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
impl SquadEvent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.message {
            crate::limits::check_max_length("SquadEvent.message", v, 4000)?;
        }
        Ok(())
    }
}

/// One Giao cho đội request and the leader turns it caused. proposal is the newest proposal, whatever its status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadRun {
    pub id: String,
    pub request: String,
    /// planning: the leader turn is in flight. proposed: a proposal waits for the user to approve or dismiss it. working: approved items are out and the leader waits for their results. done: the leader says the squad is finished. dismissed: the user dropped the proposal. failed: the last leader turn gave no usable reply, and Thử lại runs it again. stopped: the run reached its turn cap and sends nothing more.
    pub status: SquadRunStatus,
    pub turns: i64,
    #[serde(rename = "maxTurns")]
    pub max_turns: i64,
    /// One leader reply that assigns work. id is the squadRunId that the approved items carry. rows is what the leader proposed, before any edit by the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<SquadProposal>,
    /// Work items the run's approved proposals created, and how many of them are done.
    pub progress: SquadProgress,
    /// The leader's closing note once the squad is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Run này dùng chế độ gọn. Run cũ thiếu trường này được hiểu là không gọn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<bool>,
    /// Người dùng đã đọc và đóng bản tổng kết của run chế độ gọn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<bool>,
    /// Proposal IDs for compact-run child items, so the board can hide and group every task across turns.
    #[serde(
        rename = "proposalIds",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub proposal_ids: Option<Vec<String>>,
    /// Why the last leader turn gave no usable reply, shown with Thử lại.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub history: Vec<SquadEvent>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}
impl SquadRun {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.proposal {
            v.validate()?;
        }
        if let Some(v) = &self.note {
            crate::limits::check_max_length("SquadRun.note", v, 4000)?;
        }
        if let Some(v) = &self.error {
            crate::limits::check_max_length("SquadRun.error", v, 2000)?;
        }
        {
            let v = &self.history;
            crate::limits::check_max_items("SquadRun.history", v.len(), 60)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// One folder's squad runs, sent in full after every change to them and in answer to a snapshot request. A message replaces the folder's earlier one when its revision is newer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadMessage {
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub revision: i64,
    pub runs: Vec<SquadRun>,
}
impl CompanySquadMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.runs;
            crate::limits::check_max_items("CompanySquadMessage.runs", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SquadLeaderLivePhase {
    #[serde(rename = "thinking")]
    Thinking,
    #[serde(rename = "writing")]
    Writing,
}

/// What the leader's running turn has produced so far. thinking counts the model's reasoning without showing it; writing carries the tail of the answer it is writing (the proposal JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadLeaderLive {
    pub phase: SquadLeaderLivePhase,
    /// Characters produced in this phase so far.
    pub chars: i64,
    /// The last characters of the answer, while writing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "startedAt")]
    pub started_at: String,
}
impl SquadLeaderLive {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.text {
            crate::limits::check_max_length("SquadLeaderLive.text", v, 2000)?;
        }
        Ok(())
    }
}

/// A leader turn's progress, sent about once a second while it runs and once without live when it ends. Not stored: the run itself arrives in companySquad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadLiveMessage {
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
    /// What the leader's running turn has produced so far. thinking counts the model's reasoning without showing it; writing carries the tail of the answer it is writing (the proposal JSON).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<SquadLeaderLive>,
}
impl CompanySquadLiveMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadLiveMessage.workspacePath", v, 4096)?;
        }
        if let Some(v) = &self.live {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyTextDeltaMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "taskId", default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub seq: i64,
    pub text: String,
    /// Folder this text belongs to. Set by a server running several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyTextDeltaMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanyTextDeltaMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionLogEntryKind {
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "command")]
    Command,
    #[serde(rename = "verdict")]
    Verdict,
    #[serde(rename = "question")]
    Question,
    #[serde(rename = "state")]
    State,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionLogEntry {
    /// Per-session order; a replay and a live push share it.
    pub seq: i64,
    pub at: String,
    pub kind: CompanySessionLogEntryKind,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(rename = "taskId", default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub text: String,
    #[serde(rename = "toolName", default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(rename = "exitCode", default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    /// Whether a tool, command or verdict succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
}
impl CompanySessionLogEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.text;
            crate::limits::check_max_length("CompanySessionLogEntry.text", v, 4000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionLogMessage {
    /// Present on the answer to a companySessionLogRequest.
    #[serde(rename = "requestId", default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    /// True when this is history sent on request; false for a live entry.
    pub replay: bool,
    pub entries: Vec<CompanySessionLogEntry>,
}
impl CompanySessionLogMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.entries;
            crate::limits::check_max_items("CompanySessionLogMessage.entries", v.len(), 500)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HerdrAgentStatus {
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrAgent {
    #[serde(rename = "paneId")]
    pub pane_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The agent herdr detected (omp, claude, codex, ...).
    pub kind: String,
    pub status: HerdrAgentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The pane's terminal title without spinner glyphs; agents put what they are doing there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    /// The herdr workspace's label.
    #[serde(
        rename = "workspaceLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_label: Option<String>,
    /// Name of the git repository the agent's cwd belongs to; worktrees of one repository share it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Top-level directory of the git worktree the agent works in.
    #[serde(
        rename = "worktreeRoot",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<bool>,
    /// Canonical path of the open Company folder that contains the agent's cwd, the deepest match. Absent when the cwd is outside every open folder.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    /// The agent's transcript file, when the agent reported it to herdr (omp does).
    #[serde(
        rename = "sessionFile",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub session_file: Option<String>,
    /// The agent's session id, when the agent reported an id instead of a file.
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}
impl HerdrAgent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrSleepingSession {
    #[serde(rename = "paneId")]
    pub pane_id: String,
    /// The name the sleeping pane gives the session (its -Viec text), else the session file's own title or first prompt.
    pub title: String,
    /// Path of the omp session file the wake resumes.
    #[serde(rename = "sessionFile")]
    pub session_file: String,
    /// When the session was put to sleep (the moment its exit was requested).
    #[serde(rename = "sleptAt")]
    pub slept_at: String,
    /// Working directory the sleeping pane stands in; the wake resumes the session there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The herdr workspace's label.
    #[serde(
        rename = "workspaceLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_label: Option<String>,
    /// Name of the git repository the cwd belongs to; same grouping as herdr agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Top-level directory of the git worktree the session works in.
    #[serde(
        rename = "worktreeRoot",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_root: Option<String>,
    /// Canonical path of the open Company folder that contains the cwd, the deepest match. Absent when the cwd is outside every open folder.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl HerdrSleepingSession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrAgentsMessage {
    /// False when no herdr server answers; the board hides the group.
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub agents: Vec<HerdrAgent>,
    /// Omp sessions asleep in a herdr pane, waiting for a wake. A session leaves this list once herdr reports its omp agent running.
    pub sleeping: Vec<HerdrSleepingSession>,
}
impl HerdrAgentsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrScreenMessage {
    #[serde(rename = "requestId", default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    pub text: String,
    pub at: String,
}
impl HerdrScreenMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserReaperBrowser {
    /// The project folder omp runs this browser for.
    #[serde(rename = "projectDir")]
    pub project_dir: String,
    /// Page targets open on the browser's DevTools endpoint at this check.
    pub pages: i64,
    /// ISO time this browser first had zero pages in its current run of checks; null while it has pages.
    #[serde(rename = "idleSince", deserialize_with = "Option::deserialize")]
    pub idle_since: Option<String>,
    #[serde(rename = "uptimeMs")]
    pub uptime_ms: i64,
}
impl BrowserReaperBrowser {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The omp headless browsers this host's browser reaper manages, and what it
/// has stopped. Sent to privileged connections only: on a company snapshot
/// request, and after every reaper check or "Dọn ngay". `enabled: false`
/// means the reaper is off (`--no-browser-reaper` or
/// `PIXEL_AGENTS_BROWSER_REAPER=0`): nothing is probed or stopped and
/// `browsers` is empty. `reapedCount` and `freedMb` count since this server
/// started; `freedMb` is the summed working set of each stopped browser's
/// process tree, read before the stop, so it is an estimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserReaperStatusMessage {
    pub enabled: bool,
    /// Ready, non-persistent omp headless browsers whose DevTools endpoint this check could reach.
    pub browsers: Vec<BrowserReaperBrowser>,
    #[serde(rename = "reapedCount")]
    pub reaped_count: i64,
    #[serde(rename = "freedMb")]
    pub freed_mb: f64,
}
impl BrowserReaperStatusMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentToolInfoSource {
    #[serde(rename = "builtin")]
    Builtin,
    #[serde(rename = "extension")]
    Extension,
    #[serde(rename = "mcp")]
    Mcp,
    #[serde(rename = "sdk")]
    Sdk,
    #[serde(rename = "other")]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolInfo {
    pub name: String,
    pub source: AgentToolInfoSource,
    /// The MCP server a tool fronts, when it is an MCP tool.
    #[serde(rename = "mcpServer", default, skip_serializing_if = "Option::is_none")]
    pub mcp_server: Option<String>,
    /// Whether the tool is in the session's active set right now.
    pub active: bool,
}
impl AgentToolInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSkillInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whether the session read this skill.
    pub used: bool,
}
impl AgentSkillInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolUsage {
    pub name: String,
    pub count: i64,
}
impl AgentToolUsage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// live = asked the running OMP; transcript = read its session file; herdr = only what herdr knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentInfoCollectedFrom {
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "transcript")]
    Transcript,
    #[serde(rename = "herdr")]
    Herdr,
}

/// What an agent is set up with and has been doing; every list is optional because each source knows only part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentInfo {
    /// Where the agent works now (the foreground process's directory when known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The directory the agent was started in, when it differs from cwd.
    #[serde(rename = "launchCwd", default, skip_serializing_if = "Option::is_none")]
    pub launch_cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(
        rename = "sessionFile",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub session_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<AgentToolInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<AgentSkillInfo>>,
    #[serde(rename = "toolUsage", default, skip_serializing_if = "Option::is_none")]
    pub tool_usage: Option<Vec<AgentToolUsage>>,
    /// live = asked the running OMP; transcript = read its session file; herdr = only what herdr knows.
    #[serde(rename = "collectedFrom")]
    pub collected_from: AgentInfoCollectedFrom,
    #[serde(rename = "collectedAt")]
    pub collected_at: String,
    /// Why some of the info is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
impl AgentInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.tool_usage {
            crate::limits::check_max_items("AgentInfo.toolUsage", v.len(), 50)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionInfoMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    /// What an agent is set up with and has been doing; every list is optional because each source knows only part of it.
    pub info: AgentInfo,
}
impl CompanySessionInfoMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.info;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrInfoMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    /// What an agent is set up with and has been doing; every list is optional because each source knows only part of it.
    pub info: AgentInfo,
}
impl HerdrInfoMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.info;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyModelCatalogEntry {
    /// `provider/model`, the identifier a dispatch uses.
    pub id: String,
    pub provider: String,
    pub model: String,
    /// Reasoning levels this model actually accepts.
    pub thinking: Vec<String>,
    /// True only when the runtime verified native image input for this
    /// model. Never inferred from the model name: an image attachment is
    /// delivered only when this flag is true.
    #[serde(rename = "acceptsImages")]
    pub accepts_images: bool,
    /// Whether a usable credential exists, without exposing it.
    #[serde(rename = "credentialsConfigured")]
    pub credentials_configured: bool,
}
impl CompanyModelCatalogEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyModelCatalogMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub entries: Vec<CompanyModelCatalogEntry>,
}
impl CompanyModelCatalogMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OmpSessionEntry {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: i64,
    /// Set when a board session already runs this file.
    #[serde(
        rename = "boardSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub board_session_id: Option<String>,
}
impl OmpSessionEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyOmpSessionsMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub folder: String,
    pub sessions: Vec<OmpSessionEntry>,
}
impl CompanyOmpSessionsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.sessions;
            crate::limits::check_max_items("CompanyOmpSessionsMessage.sessions", v.len(), 200)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkspaceSession {
    pub id: String,
    pub code: String,
    pub name: String,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    pub role: CompanyRole,
    pub status: String,
}
impl CompanyWorkspaceSession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkspaceEntry {
    pub path: String,
    /// The display name the user gave this folder. Absent means the folder's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The folder this board is showing.
    pub active: bool,
    /// Whether its Company is running on this server (its agents keep working while another folder is shown).
    pub open: bool,
    pub working: i64,
    /// Sessions or Contracts waiting on the user.
    pub waiting: i64,
    /// An open folder whose directory is no longer on disk. It stays listed once until it is forgotten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    /// The folder's live (not archived) sessions, so the board's tree shows what is inside a folder it is not showing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<Vec<CompanyWorkspaceSession>>,
}
impl CompanyWorkspaceEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.name {
            crate::limits::check_max_length("CompanyWorkspaceEntry.name", v, 80)?;
        }
        if let Some(v) = &self.sessions {
            crate::limits::check_max_items("CompanyWorkspaceEntry.sessions", v.len(), 100)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkspacesMessage {
    pub workspaces: Vec<CompanyWorkspaceEntry>,
}
impl CompanyWorkspacesMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspaces;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactPage {
    pub id: String,
    pub offset: i64,
    #[serde(rename = "totalBytes")]
    pub total_bytes: i64,
    #[serde(rename = "dataBase64")]
    pub data_base64: String,
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub eof: bool,
}
impl ArtifactPage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyArtifactPageMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub page: ArtifactPage,
}
impl CompanyArtifactPageMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyFileEntryKind {
    #[serde(rename = "file")]
    File,
    #[serde(rename = "directory")]
    Directory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileEntry {
    pub name: String,
    /// Workspace-relative path with forward slashes.
    pub path: String,
    pub kind: CompanyFileEntryKind,
    #[serde(rename = "sizeBytes", default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i64>,
    #[serde(
        rename = "modifiedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub modified_at: Option<String>,
}
impl CompanyFileEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileListMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
    pub entries: Vec<CompanyFileEntry>,
}
impl CompanyFileListMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyFileContentEncoding {
    #[serde(rename = "utf8")]
    Utf8,
    #[serde(rename = "base64")]
    Base64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileContent {
    pub path: String,
    #[serde(rename = "totalBytes")]
    pub total_bytes: i64,
    pub offset: i64,
    pub encoding: CompanyFileContentEncoding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(
        rename = "dataBase64",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub data_base64: Option<String>,
    #[serde(rename = "mediaType", default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub truncated: bool,
}
impl CompanyFileContent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileReadMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub content: CompanyFileContent,
}
impl CompanyFileReadMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyAttachmentUploadedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub attachment: PromptAttachment,
}
impl CompanyAttachmentUploadedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Outcome of the last real read. With `error`, the snapshots are the previous ones, marked stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageLimitsMessageStatus {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "unauthenticated")]
    Unauthenticated,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaCapacityRow {
    pub provider: String,
    /// The window id the capacity sums over, e.g. `5h` or `7d`.
    pub window: String,
    #[serde(rename = "durationMs")]
    pub duration_ms: i64,
    /// The meter the window belongs to (chat, fable), when OMP names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter: Option<String>,
    pub accounts: i64,
    /// Account-equivalents used, summed across the provider's accounts.
    #[serde(rename = "usedAccounts")]
    pub used_accounts: f64,
    /// Account-equivalents still available, summed across the provider's accounts.
    #[serde(rename = "remainingAccounts")]
    pub remaining_accounts: f64,
}
impl QuotaCapacityRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageLimitsMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// When the read that produced these numbers ran. A cached reply keeps its original time.
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    /// Outcome of the last real read. With `error`, the snapshots are the previous ones, marked stale.
    pub status: UsageLimitsMessageStatus,
    /// Redacted diagnostic, present for any status other than available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// True when this reply reused an earlier read, so no process ran for it.
    pub cached: bool,
    pub snapshots: Vec<QuotaSnapshot>,
    pub capacity: Vec<QuotaCapacityRow>,
}
impl UsageLimitsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageHistoryEntry {
    #[serde(rename = "recordedAt")]
    pub recorded_at: String,
    pub provider: String,
    /// OMP's identity key for the account, redacted.
    #[serde(rename = "accountKey")]
    pub account_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(rename = "limitId")]
    pub limit_id: String,
    pub label: String,
    #[serde(
        rename = "windowLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub window_label: Option<String>,
    /// Used over limit. Absent for a limit that reports only a balance, which has no window to fill.
    #[serde(
        rename = "usedFraction",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub used_fraction: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(rename = "resetAt", default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<String>,
}
impl UsageHistoryEntry {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClientBurnMetricsItem {
    pub key: String,
    pub value: f64,
}
impl UsageClientBurnMetricsItem {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClientBurn {
    pub name: String,
    /// The numeric fields OMP reports for this client, one row each.
    pub metrics: Vec<UsageClientBurnMetricsItem>,
}
impl UsageClientBurn {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageHistoryMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    /// Start of the window the history covers.
    #[serde(rename = "sinceAt")]
    pub since_at: String,
    pub days: i64,
    pub entries: Vec<UsageHistoryEntry>,
    /// Per-client burn; empty when OMP reports no client for the window.
    pub clients: Vec<UsageClientBurn>,
}
impl UsageHistoryMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The window these totals cover, as requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageStatsMessageRange {
    #[serde(rename = "7d")]
    V7d,
    #[serde(rename = "30d")]
    V30d,
    #[serde(rename = "all")]
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsTotals {
    #[serde(rename = "totalRequests")]
    pub total_requests: i64,
    #[serde(rename = "successfulRequests")]
    pub successful_requests: i64,
    #[serde(rename = "failedRequests")]
    pub failed_requests: i64,
    #[serde(rename = "errorRate")]
    pub error_rate: f64,
    #[serde(rename = "totalInputTokens")]
    pub total_input_tokens: i64,
    #[serde(rename = "totalOutputTokens")]
    pub total_output_tokens: i64,
    #[serde(rename = "totalCacheReadTokens")]
    pub total_cache_read_tokens: i64,
    #[serde(rename = "totalCacheWriteTokens")]
    pub total_cache_write_tokens: i64,
    /// Cache-read tokens over all input-side tokens, as OMP computes it.
    #[serde(rename = "cacheRate")]
    pub cache_rate: f64,
    /// Share of the uncached prompt cost saved by caching, 0-1 as OMP computes it (negative when cache writes cost more than reads save). Not a dollar amount.
    #[serde(rename = "cacheSavings")]
    pub cache_savings: f64,
    /// USD. Partial when unpricedRequests is above zero.
    #[serde(rename = "totalCost")]
    pub total_cost: f64,
    #[serde(rename = "unpricedRequests")]
    pub unpriced_requests: i64,
    #[serde(rename = "totalPremiumRequests")]
    pub total_premium_requests: f64,
    /// Average request duration in ms. Absent when no request in the group was timed.
    #[serde(
        rename = "avgDuration",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub avg_duration: Option<f64>,
    /// Average time to first token in ms. Absent when no request in the group reported one.
    #[serde(rename = "avgTtft", default, skip_serializing_if = "Option::is_none")]
    pub avg_ttft: Option<f64>,
    /// Average output speed in tokens per second. Absent when no request in the group reported one.
    #[serde(
        rename = "avgTokensPerSecond",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub avg_tokens_per_second: Option<f64>,
    #[serde(rename = "firstAt", default, skip_serializing_if = "Option::is_none")]
    pub first_at: Option<String>,
    #[serde(rename = "lastAt", default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<String>,
}
impl UsageStatsTotals {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsModelRow {
    pub model: String,
    pub provider: String,
    pub totals: UsageStatsTotals,
}
impl UsageStatsModelRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsFolderRow {
    /// The folder as OMP names it, e.g. `/D//`. The page pretty-prints it.
    pub folder: String,
    pub totals: UsageStatsTotals,
}
impl UsageStatsFolderRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsAgentRow {
    #[serde(rename = "agentType")]
    pub agent_type: String,
    #[serde(rename = "totalRequests")]
    pub total_requests: i64,
    #[serde(rename = "totalInputTokens")]
    pub total_input_tokens: i64,
    #[serde(rename = "totalOutputTokens")]
    pub total_output_tokens: i64,
    #[serde(rename = "totalCacheReadTokens")]
    pub total_cache_read_tokens: i64,
    #[serde(rename = "totalCacheWriteTokens")]
    pub total_cache_write_tokens: i64,
    #[serde(rename = "totalCost")]
    pub total_cost: f64,
}
impl UsageStatsAgentRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsTimePoint {
    pub timestamp: String,
    pub requests: i64,
    pub errors: i64,
    pub tokens: i64,
    pub cost: f64,
}
impl UsageStatsTimePoint {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsModelPerformancePoint {
    pub timestamp: String,
    pub model: String,
    pub provider: String,
    pub requests: i64,
    /// Average time to first token in ms. Absent when no request in the point was timed.
    #[serde(rename = "avgTtft", default, skip_serializing_if = "Option::is_none")]
    pub avg_ttft: Option<f64>,
    /// Average output speed in tokens per second. Absent when no request in the point was timed.
    #[serde(
        rename = "avgTokensPerSecond",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub avg_tokens_per_second: Option<f64>,
}
impl UsageStatsModelPerformancePoint {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsCostPoint {
    pub timestamp: String,
    pub model: String,
    pub provider: String,
    pub cost: f64,
    #[serde(rename = "costInput")]
    pub cost_input: f64,
    #[serde(rename = "costOutput")]
    pub cost_output: f64,
    #[serde(rename = "costCacheRead")]
    pub cost_cache_read: f64,
    #[serde(rename = "costCacheWrite")]
    pub cost_cache_write: f64,
    pub requests: i64,
    #[serde(rename = "unpricedRequests")]
    pub unpriced_requests: i64,
}
impl UsageStatsCostPoint {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    /// The window these totals cover, as requested.
    pub range: UsageStatsMessageRange,
    /// Start of the window; absent for `all`.
    #[serde(rename = "sinceAt", default, skip_serializing_if = "Option::is_none")]
    pub since_at: Option<String>,
    /// Newest omp request in the whole history, whatever the window; absent when stats.db holds none.
    #[serde(
        rename = "lastActivityAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_activity_at: Option<String>,
    pub overall: UsageStatsTotals,
    #[serde(rename = "byModel")]
    pub by_model: Vec<UsageStatsModelRow>,
    #[serde(rename = "byFolder")]
    pub by_folder: Vec<UsageStatsFolderRow>,
    #[serde(rename = "byAgentType")]
    pub by_agent_type: Vec<UsageStatsAgentRow>,
    #[serde(rename = "timeSeries")]
    pub time_series: Vec<UsageStatsTimePoint>,
    #[serde(rename = "modelPerformanceSeries")]
    pub model_performance_series: Vec<UsageStatsModelPerformancePoint>,
    #[serde(rename = "costSeries")]
    pub cost_series: Vec<UsageStatsCostPoint>,
}
impl UsageStatsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClaudeTokens {
    pub input: i64,
    pub output: i64,
    #[serde(rename = "cacheRead")]
    pub cache_read: i64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: i64,
}
impl UsageClaudeTokens {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClaudeDay {
    /// Local calendar day, YYYY-MM-DD.
    pub day: String,
    pub requests: i64,
    pub tokens: UsageClaudeTokens,
}
impl UsageClaudeDay {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClaudeAccount {
    /// Account number as doi_claude writes it (`1` for acc1). Absent for sessions no account map names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub sessions: i64,
    pub requests: i64,
    pub tokens: UsageClaudeTokens,
    /// Days with any usage in the window, oldest first.
    pub daily: Vec<UsageClaudeDay>,
}
impl UsageClaudeAccount {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Claude Code token usage per account, read from ~/.claude/projects transcripts and mapped to an account through ~/.claude-session-acc.json. Only usage fields are read; nothing else from the transcripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClaudeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    pub days: i64,
    #[serde(rename = "sinceAt")]
    pub since_at: String,
    /// False while transcripts in the window are still unread; ask again for the rest.
    pub complete: bool,
    #[serde(rename = "scannedBytes")]
    pub scanned_bytes: i64,
    #[serde(rename = "totalBytes")]
    pub total_bytes: i64,
    /// Newest Claude Code request read so far, whatever the window.
    #[serde(
        rename = "lastActivityAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_activity_at: Option<String>,
    /// Every known account (zero when idle), then the unmapped bucket when it holds usage.
    pub accounts: Vec<UsageClaudeAccount>,
}
impl UsageClaudeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.days;
            crate::limits::check_int_enum("UsageClaudeMessage.days", *v, &[7, 30])?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LedgerDatabaseStatusState {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "unreadable")]
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerDatabaseStatus {
    pub state: LedgerDatabaseStatusState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
impl LedgerDatabaseStatus {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerDirtyFile {
    pub path: String,
    /// Two-character porcelain status, e.g. " M", "A ", "??".
    pub status: String,
}
impl LedgerDirtyFile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerWorktree {
    pub path: String,
    /// Canonical path of the open Company folder that contains this checkout, the deepest match. Absent when the checkout is outside every open folder.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    pub name: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    /// Short commit id; empty when the checkout has no commit yet.
    pub head: String,
    #[serde(rename = "isMain")]
    pub is_main: bool,
    /// Commits on this checkout's HEAD that origin/main lacks.
    pub ahead: i64,
    /// Commits on origin/main that this checkout's HEAD lacks.
    pub behind: i64,
    #[serde(rename = "dirtyCount")]
    pub dirty_count: i64,
    #[serde(rename = "dirtyFiles")]
    pub dirty_files: Vec<LedgerDirtyFile>,
    /// HEAD is an ancestor of origin/main (its work is already in main).
    pub merged: bool,
    #[serde(rename = "hasUpstream")]
    pub has_upstream: bool,
    /// Commits on HEAD that the upstream lacks; null with no upstream or when the count failed.
    #[serde(deserialize_with = "Option::deserialize")]
    pub unpushed: Option<i64>,
    #[serde(rename = "lastCommitSubject")]
    pub last_commit_subject: String,
    #[serde(rename = "lastCommitAt", deserialize_with = "Option::deserialize")]
    pub last_commit_at: Option<String>,
    #[serde(rename = "sessionIds")]
    pub session_ids: Vec<String>,
    #[serde(rename = "gitError", default, skip_serializing_if = "Option::is_none")]
    pub git_error: Option<String>,
}
impl LedgerWorktree {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.dirty_files;
            crate::limits::check_max_items("LedgerWorktree.dirtyFiles", v.len(), 200)?;
        }
        {
            let v = &self.last_commit_subject;
            crate::limits::check_max_length("LedgerWorktree.lastCommitSubject", v, 200)?;
        }
        {
            let v = &self.session_ids;
            crate::limits::check_max_items("LedgerWorktree.sessionIds", v.len(), 40)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerRepo {
    /// Main repository root, forward slashes.
    pub repo: String,
    pub name: String,
    pub worktrees: Vec<LedgerWorktree>,
    /// Canonical path of the open Company folder that contains this repo, the deepest match. Absent when the repo is outside every open folder.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl LedgerRepo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.worktrees;
            crate::limits::check_max_items("LedgerRepo.worktrees", v.len(), 40)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerUnscannedFolder {
    pub path: String,
    /// Canonical path of the open Company folder that contains this folder, the deepest match. Absent when the folder is outside every open folder.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl LedgerUnscannedFolder {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSession {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    /// main or sub (sub-agents spawned by a main session).
    #[serde(rename = "agentKind")]
    pub agent_kind: String,
    #[serde(rename = "agentName")]
    pub agent_name: String,
    #[serde(
        rename = "parentId",
        default,
        skip_serializing_if = "Option::is_none",
        with = "::serde_with::rust::double_option"
    )]
    pub parent_id: Option<Option<String>>,
    /// ended_at is NULL in the ledger.
    pub open: bool,
    /// Open and heartbeat within the last 60 seconds.
    pub live: bool,
    pub state: String,
    pub cwd: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub repo: Option<String>,
    /// Checkout of the session's most recent file or shell event that names one.
    #[serde(deserialize_with = "Option::deserialize")]
    pub checkout: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "lastIntent", deserialize_with = "Option::deserialize")]
    pub last_intent: Option<String>,
    #[serde(rename = "lastCallAt", deserialize_with = "Option::deserialize")]
    pub last_call_at: Option<String>,
    pub calls5m: i64,
    pub calls30m: i64,
    pub spamming: bool,
    #[serde(rename = "spamReason", deserialize_with = "Option::deserialize")]
    pub spam_reason: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub pid: Option<i64>,
}
impl LedgerSession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerPending {
    pub checkout: String,
    #[serde(rename = "sessionId", deserialize_with = "Option::deserialize")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    pub dirty: i64,
    pub unpushed: i64,
    #[serde(rename = "notInMain")]
    pub not_in_main: i64,
    #[serde(rename = "hasRemote")]
    pub has_remote: bool,
    pub ts: String,
}
impl LedgerPending {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerNotice {
    pub id: i64,
    pub ts: String,
    #[serde(rename = "toSession")]
    pub to_session: String,
    #[serde(rename = "fromSession", deserialize_with = "Option::deserialize")]
    pub from_session: Option<String>,
    #[serde(rename = "relKey", deserialize_with = "Option::deserialize")]
    pub rel_key: Option<String>,
    pub content: String,
}
impl LedgerNotice {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.content;
            crate::limits::check_max_length("LedgerNotice.content", v, 400)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerMainWrite {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub ts: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub tool: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub path: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub intent: Option<String>,
}
impl LedgerMainWrite {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LedgerOverlapScanState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "partial")]
    Partial,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOverlapHunk {
    pub line: i64,
    pub symbol: String,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}
impl LedgerOverlapHunk {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.ours;
            crate::limits::check_max_items("LedgerOverlapHunk.ours", v.len(), 6)?;
        }
        {
            let v = &self.theirs;
            crate::limits::check_max_items("LedgerOverlapHunk.theirs", v.len(), 6)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOverlapConflict {
    pub file: String,
    pub hunks: Vec<LedgerOverlapHunk>,
}
impl LedgerOverlapConflict {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.hunks;
            crate::limits::check_max_items("LedgerOverlapConflict.hunks", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOverlapPair {
    pub a: String,
    pub b: String,
    #[serde(rename = "aLabel")]
    pub a_label: String,
    #[serde(rename = "bLabel")]
    pub b_label: String,
    pub conflicts: Vec<LedgerOverlapConflict>,
    /// Files both lanes changed in separate hunks that git or Mergiraf merges by itself.
    pub auto: Vec<String>,
}
impl LedgerOverlapPair {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.conflicts;
            crate::limits::check_max_items("LedgerOverlapPair.conflicts", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.auto;
            crate::limits::check_max_items("LedgerOverlapPair.auto", v.len(), 100)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOverlapMain {
    pub lane: String,
    pub label: String,
    pub conflicts: Vec<LedgerOverlapConflict>,
}
impl LedgerOverlapMain {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.conflicts;
            crate::limits::check_max_items("LedgerOverlapMain.conflicts", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// Last overlap.py scan of one repository. `state` says whether the answer is complete.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOverlapScan {
    pub repo: String,
    pub state: LedgerOverlapScanState,
    #[serde(rename = "startedAt", deserialize_with = "Option::deserialize")]
    pub started_at: Option<String>,
    #[serde(rename = "finishedAt", deserialize_with = "Option::deserialize")]
    pub finished_at: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub base: Option<String>,
    pub lanes: i64,
    pub pairs: Vec<LedgerOverlapPair>,
    pub main: Vec<LedgerOverlapMain>,
    /// Labels of checks the budget did not reach. Unchecked is not clean.
    pub pending: Vec<String>,
    pub complete: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}
impl LedgerOverlapScan {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pairs;
            crate::limits::check_max_items("LedgerOverlapScan.pairs", v.len(), 200)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.main;
            crate::limits::check_max_items("LedgerOverlapScan.main", v.len(), 40)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.pending;
            crate::limits::check_max_items("LedgerOverlapScan.pending", v.len(), 200)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerMergeBlock {
    pub repo: String,
    pub branch: String,
    pub at: String,
    #[serde(rename = "briefPath")]
    pub brief_path: String,
    pub files: Vec<String>,
}
impl LedgerMergeBlock {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The documented rule that flags a session as spamming. See CLAUDE.md, Board UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSpamRule {
    #[serde(rename = "windowMinutes")]
    pub window_minutes: i64,
    #[serde(rename = "callsPerWindow")]
    pub calls_per_window: i64,
    #[serde(rename = "sameIntentPerWindow")]
    pub same_intent_per_window: i64,
    #[serde(rename = "lookbackMinutes")]
    pub lookback_minutes: i64,
}
impl LedgerSpamRule {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerView {
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    pub database: LedgerDatabaseStatus,
    pub repos: Vec<LedgerRepo>,
    /// Folders named by recent ledger events that are not git repositories.
    #[serde(rename = "unscannedFolders")]
    pub unscanned_folders: Vec<LedgerUnscannedFolder>,
    pub sessions: Vec<LedgerSession>,
    pub pending: Vec<LedgerPending>,
    /// Ledger notices not yet delivered to their session (delivered = 0), newest first.
    pub notices: Vec<LedgerNotice>,
    /// Edits and writes made in a main checkout during the last 24 hours, newest first.
    #[serde(rename = "mainWrites")]
    pub main_writes: Vec<LedgerMainWrite>,
    pub overlaps: Vec<LedgerOverlapScan>,
    #[serde(rename = "mergeBlocks")]
    pub merge_blocks: Vec<LedgerMergeBlock>,
    /// The documented rule that flags a session as spamming. See CLAUDE.md, Board UI.
    #[serde(rename = "spamRule")]
    pub spam_rule: LedgerSpamRule,
}
impl LedgerView {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.repos;
            crate::limits::check_max_items("LedgerView.repos", v.len(), 24)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.unscanned_folders;
            crate::limits::check_max_items("LedgerView.unscannedFolders", v.len(), 50)?;
        }
        {
            let v = &self.sessions;
            crate::limits::check_max_items("LedgerView.sessions", v.len(), 400)?;
        }
        {
            let v = &self.pending;
            crate::limits::check_max_items("LedgerView.pending", v.len(), 200)?;
        }
        {
            let v = &self.notices;
            crate::limits::check_max_items("LedgerView.notices", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.main_writes;
            crate::limits::check_max_items("LedgerView.mainWrites", v.len(), 50)?;
        }
        {
            let v = &self.overlaps;
            crate::limits::check_max_items("LedgerView.overlaps", v.len(), 24)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// The whole ledger view. With requestId it answers a ledgerViewRequest; without it, it is a broadcast sent to privileged clients when the view changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSnapshotMessage {
    #[serde(rename = "requestId", default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub view: LedgerView,
}
impl LedgerSnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.view;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOpenSpecChange {
    pub repo: String,
    #[serde(rename = "repoName")]
    pub repo_name: String,
    pub worktree: String,
    #[serde(rename = "worktreeName")]
    pub worktree_name: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    pub id: String,
    pub summary: String,
    #[serde(rename = "completedTasks")]
    pub completed_tasks: i64,
    #[serde(rename = "totalTasks")]
    pub total_tasks: i64,
    #[serde(rename = "progressPercent", deserialize_with = "Option::deserialize")]
    pub progress_percent: Option<i64>,
    #[serde(rename = "hasProposal")]
    pub has_proposal: bool,
    #[serde(rename = "hasTasks")]
    pub has_tasks: bool,
    #[serde(rename = "hasHandoff")]
    pub has_handoff: bool,
}
impl LedgerOpenSpecChange {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.progress_percent {
            crate::limits::check_max_int("LedgerOpenSpecChange.progressPercent", *v, 100)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOpenSpecSnapshotMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub changes: Vec<LedgerOpenSpecChange>,
}
impl LedgerOpenSpecSnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.changes;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LedgerOpenSpecFileName {
    #[serde(rename = "proposal.md")]
    ProposalMd,
    #[serde(rename = "tasks.md")]
    TasksMd,
    #[serde(rename = "handoff.md")]
    HandoffMd,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOpenSpecFileMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub worktree: String,
    #[serde(rename = "changeId")]
    pub change_id: String,
    pub file: LedgerOpenSpecFileName,
    pub ok: bool,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LedgerOpenSpecFileMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTimelineBucket {
    pub index: i64,
    pub edit: i64,
    pub bash: i64,
    pub read: i64,
    pub other: i64,
    pub intents: Vec<String>,
    pub files: Vec<String>,
}
impl LedgerTimelineBucket {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.index;
            crate::limits::check_max_int("LedgerTimelineBucket.index", *v, 59)?;
        }
        {
            let v = &self.intents;
            crate::limits::check_max_items("LedgerTimelineBucket.intents", v.len(), 3)?;
            for v in v {
                crate::limits::check_max_length("LedgerTimelineBucket.intents[]", v, 160)?;
            }
        }
        {
            let v = &self.files;
            crate::limits::check_max_items("LedgerTimelineBucket.files", v.len(), 5)?;
            for v in v {
                crate::limits::check_max_length("LedgerTimelineBucket.files[]", v, 260)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTimelineLane {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "agentKind")]
    pub agent_kind: String,
    #[serde(rename = "agentName")]
    pub agent_name: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub repo: Option<String>,
    pub spamming: bool,
    #[serde(rename = "spamReason", deserialize_with = "Option::deserialize")]
    pub spam_reason: Option<String>,
    pub total: i64,
    /// Non-empty buckets only.
    pub buckets: Vec<LedgerTimelineBucket>,
}
impl LedgerTimelineLane {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.buckets;
            crate::limits::check_max_items("LedgerTimelineLane.buckets", v.len(), 60)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSharedFile {
    pub a: String,
    pub b: String,
    pub path: String,
    pub bucket: i64,
}
impl LedgerSharedFile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.bucket;
            crate::limits::check_max_int("LedgerSharedFile.bucket", *v, 59)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTimeline {
    #[serde(rename = "windowMinutes")]
    pub window_minutes: i64,
    /// Window length divided by 60 buckets.
    #[serde(rename = "bucketSeconds")]
    pub bucket_seconds: i64,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "endedAt")]
    pub ended_at: String,
    pub lanes: Vec<LedgerTimelineLane>,
    /// Pairs of sessions that edited the same file within one bucket.
    pub shared: Vec<LedgerSharedFile>,
    pub truncated: bool,
}
impl LedgerTimeline {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.lanes;
            crate::limits::check_max_items("LedgerTimeline.lanes", v.len(), 150)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.shared;
            crate::limits::check_max_items("LedgerTimeline.shared", v.len(), 200)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTimelineMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub timeline: LedgerTimeline,
}
impl LedgerTimelineMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.timeline;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerFileDiffMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    pub worktree: String,
    pub path: String,
    /// Unified diff text, cut to a fixed byte budget when `truncated` is true.
    pub diff: String,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LedgerFileDiffMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerFileTouch {
    pub ts: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "agentKind", deserialize_with = "Option::deserialize")]
    pub agent_kind: Option<String>,
    #[serde(rename = "agentName", deserialize_with = "Option::deserialize")]
    pub agent_name: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub checkout: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub tool: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub intent: Option<String>,
}
impl LedgerFileTouch {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerFileHistoryMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
    pub entries: Vec<LedgerFileTouch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LedgerFileHistoryMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.entries;
            crate::limits::check_max_items("LedgerFileHistoryMessage.entries", v.len(), 200)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerAgentMessage {
    pub id: i64,
    pub ts: String,
    #[serde(rename = "toSession")]
    pub to_session: String,
    #[serde(rename = "fromSession", deserialize_with = "Option::deserialize")]
    pub from_session: Option<String>,
    #[serde(rename = "relKey", deserialize_with = "Option::deserialize")]
    pub rel_key: Option<String>,
    pub content: String,
    pub delivered: i64,
    #[serde(rename = "fromKind", deserialize_with = "Option::deserialize")]
    pub from_kind: Option<String>,
    #[serde(rename = "fromCwd", deserialize_with = "Option::deserialize")]
    pub from_cwd: Option<String>,
    #[serde(rename = "toKind", deserialize_with = "Option::deserialize")]
    pub to_kind: Option<String>,
    #[serde(rename = "toCwd", deserialize_with = "Option::deserialize")]
    pub to_cwd: Option<String>,
}
impl LedgerAgentMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHandoff {
    pub worktree: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    pub path: String,
    #[serde(rename = "modifiedAt")]
    pub modified_at: String,
    pub goal: String,
    pub status: String,
    #[serde(rename = "openQuestions")]
    pub open_questions: String,
}
impl LedgerHandoff {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCoordinationMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub messages: Vec<LedgerAgentMessage>,
    pub handoffs: Vec<LedgerHandoff>,
}
impl LedgerCoordinationMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerToolUsageRow {
    pub cli: String,
    pub kind: String,
    pub name: String,
    pub calls: i64,
    pub ok: i64,
    pub err: i64,
    pub sessions: i64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub last: Option<String>,
    #[serde(rename = "topErrors")]
    pub top_errors: Vec<(String, i64)>,
}
impl LedgerToolUsageRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LedgerTokenUsageRowKind {
    #[serde(rename = "main")]
    Main,
    #[serde(rename = "subagent")]
    Subagent,
    #[serde(rename = "skill")]
    Skill,
    #[serde(rename = "plugin")]
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTokenUsageRow {
    pub kind: LedgerTokenUsageRowKind,
    pub name: String,
    pub input: i64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: i64,
    #[serde(rename = "cacheRead")]
    pub cache_read: i64,
    pub output: i64,
    pub messages: i64,
    pub units: f64,
    /// units / totalUnits, 0..1.
    pub share: f64,
    pub models: Vec<String>,
}
impl LedgerTokenUsageRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Estimated Claude token usage from local transcripts, in units of Sonnet input tokens (cache write 1.25, cache read 0.1, output 5; Opus 5/3, Haiku 1/3). Skill and plugin rows overlap main and subagent rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTokenUsage {
    #[serde(rename = "totalUnits")]
    pub total_units: f64,
    pub rows: Vec<LedgerTokenUsageRow>,
}
impl LedgerTokenUsage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerToolUsageMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    pub running: bool,
    #[serde(rename = "generatedAt", deserialize_with = "Option::deserialize")]
    pub generated_at: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub days: Option<i64>,
    pub transcripts: std::collections::BTreeMap<String, i64>,
    pub rows: Vec<LedgerToolUsageRow>,
    #[serde(rename = "unusedSkills")]
    pub unused_skills: std::collections::BTreeMap<String, Vec<String>>,
    /// Estimated Claude token usage from local transcripts, in units of Sonnet input tokens (cache write 1.25, cache read 0.1, output 5; Opus 5/3, Haiku 1/3). Skill and plugin rows overlap main and subagent rows.
    #[serde(rename = "tokenUsage")]
    pub token_usage: LedgerTokenUsage,
    /// Claude skills installed in ~/.claude/skills, unused in the window and still fully loaded (no skillOverrides entry or `on`).
    #[serde(rename = "nameOnlyCandidates")]
    pub name_only_candidates: Vec<String>,
    pub reason: String,
}
impl LedgerToolUsageMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCommandResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    /// Vietnamese refusal or failure reason when ok is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<Vec<String>>,
}
impl LedgerCommandResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.delivered {
            crate::limits::check_max_items("LedgerCommandResultMessage.delivered", v.len(), 20)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetMachineState {
    #[serde(rename = "online")]
    Online,
    #[serde(rename = "stale")]
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetSessionEngine {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "thinkrail")]
    Thinkrail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetPullRequestState {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "merged")]
    Merged,
    #[serde(rename = "closed")]
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetPullRequestCi {
    #[serde(rename = "green")]
    Green,
    #[serde(rename = "red")]
    Red,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "none")]
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetPullRequest {
    pub number: i64,
    pub state: FleetPullRequestState,
    #[serde(rename = "isDraft")]
    pub is_draft: bool,
    /// APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED or null (no decision yet).
    #[serde(rename = "reviewDecision", deserialize_with = "Option::deserialize")]
    pub review_decision: Option<String>,
    pub url: String,
    pub ci: FleetPullRequestCi,
    #[serde(rename = "failedChecks")]
    pub failed_checks: Vec<String>,
}
impl FleetPullRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.failed_checks;
            crate::limits::check_max_items("FleetPullRequest.failedChecks", v.len(), 20)?;
            for v in v {
                crate::limits::check_max_length("FleetPullRequest.failedChecks[]", v, 160)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetRepoSnapshot {
    /// Absolute path on the machine; the key for a diff request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub name: String,
    pub branch: String,
    pub ahead: i64,
    pub behind: i64,
    #[serde(rename = "dirtyCount")]
    pub dirty_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
    #[serde(
        rename = "pullRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request: Option<FleetPullRequest>,
}
impl FleetRepoSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.pull_request {
            v.validate()?;
        }
        Ok(())
    }
}

/// An open Lavish review session on a cloud machine (served on the machine's loopback only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLavishSession {
    pub key: String,
    pub file: String,
}
impl FleetLavishSession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTmuxSession {
    pub name: String,
    pub attached: bool,
    #[serde(rename = "idleSeconds")]
    pub idle_seconds: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<FleetSessionEngine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The pane shows a menu waiting for the user's choice (a Claude permission prompt or question), read from the bottom of the tmux pane. Absent when it does not, or was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<bool>,
    /// What that menu asks, as one line (the question, then its numbered options). Present only with `asking`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// The user's last prompts to this Claude session, newest first, read from its transcript on the machine. Absent when none were read.
    #[serde(
        rename = "recentRequests",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub recent_requests: Option<Vec<String>>,
}
impl FleetTmuxSession {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.question {
            crate::limits::check_max_length("FleetTmuxSession.question", v, 300)?;
        }
        if let Some(v) = &self.recent_requests {
            crate::limits::check_max_items("FleetTmuxSession.recentRequests", v.len(), 5)?;
            for v in v {
                crate::limits::check_max_length("FleetTmuxSession.recentRequests[]", v, 300)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitGuardWorktree {
    pub path: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    pub head: String,
    pub unpushed: i64,
    #[serde(rename = "unpushedSubjects")]
    pub unpushed_subjects: Vec<String>,
    #[serde(rename = "backedUp")]
    pub backed_up: bool,
    pub dirty: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignored: Option<i64>,
    #[serde(
        rename = "dirtyKnown",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dirty_known: Option<bool>,
    #[serde(
        rename = "dirtyOldestMinutes",
        deserialize_with = "Option::deserialize"
    )]
    pub dirty_oldest_minutes: Option<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub op: Option<String>,
    #[serde(rename = "mergedToMain")]
    pub merged_to_main: bool,
    #[serde(rename = "idleDays")]
    pub idle_days: i64,
    #[serde(
        rename = "idleMinutes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub idle_minutes: Option<i64>,
    pub prunable: bool,
}
impl GitGuardWorktree {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("GitGuardWorktree.path", v, 500)?;
        }
        if let Some(v) = &self.branch {
            crate::limits::check_max_length("GitGuardWorktree.branch", v, 256)?;
        }
        {
            let v = &self.head;
            crate::limits::check_max_length("GitGuardWorktree.head", v, 64)?;
        }
        {
            let v = &self.unpushed_subjects;
            crate::limits::check_max_items("GitGuardWorktree.unpushedSubjects", v.len(), 5)?;
            for v in v {
                crate::limits::check_max_length("GitGuardWorktree.unpushedSubjects[]", v, 200)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitGuardRepo {
    pub repo: String,
    pub worktrees: Vec<GitGuardWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stashes: Option<i64>,
}
impl GitGuardRepo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.repo;
            crate::limits::check_max_length("GitGuardRepo.repo", v, 500)?;
        }
        {
            let v = &self.worktrees;
            crate::limits::check_max_items("GitGuardRepo.worktrees", v.len(), 100)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitGuardRiskLevel {
    #[serde(rename = "red")]
    Red,
    #[serde(rename = "yellow")]
    Yellow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitGuardRiskKind {
    #[serde(rename = "unpushed")]
    Unpushed,
    #[serde(rename = "dirty")]
    Dirty,
    #[serde(rename = "stash")]
    Stash,
    #[serde(rename = "op")]
    Op,
    #[serde(rename = "prunable")]
    Prunable,
    #[serde(rename = "detached")]
    Detached,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitGuardRisk {
    pub level: GitGuardRiskLevel,
    pub kind: GitGuardRiskKind,
    pub repo: String,
    pub path: String,
    pub detail: String,
}
impl GitGuardRisk {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.repo;
            crate::limits::check_max_length("GitGuardRisk.repo", v, 500)?;
        }
        {
            let v = &self.path;
            crate::limits::check_max_length("GitGuardRisk.path", v, 500)?;
        }
        {
            let v = &self.detail;
            crate::limits::check_max_length("GitGuardRisk.detail", v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitGuardReport {
    pub machine: String,
    #[serde(rename = "scannedAt")]
    pub scanned_at: String,
    pub repos: Vec<GitGuardRepo>,
    pub risks: Vec<GitGuardRisk>,
}
impl GitGuardReport {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.machine;
            crate::limits::check_max_length("GitGuardReport.machine", v, 100)?;
        }
        {
            let v = &self.scanned_at;
            crate::limits::check_max_length("GitGuardReport.scannedAt", v, 40)?;
        }
        {
            let v = &self.repos;
            crate::limits::check_max_items("GitGuardReport.repos", v.len(), 20)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.risks;
            crate::limits::check_max_items("GitGuardReport.risks", v.len(), 100)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetMachineSnapshot {
    #[serde(rename = "agentId")]
    pub agent_id: String,
    #[serde(rename = "receivedAt")]
    pub received_at: i64,
    pub state: FleetMachineState,
    #[serde(rename = "sessionCount")]
    pub session_count: i64,
    pub engines: Vec<FleetSessionEngine>,
    pub repos: Vec<FleetRepoSnapshot>,
    #[serde(
        rename = "diskFreeGb",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub disk_free_gb: Option<f64>,
    #[serde(
        rename = "skillVersion",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub skill_version: Option<String>,
    #[serde(
        rename = "skillStale",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub skill_stale: Option<bool>,
    #[serde(rename = "taskSlugs", default, skip_serializing_if = "Option::is_none")]
    pub task_slugs: Option<Vec<String>>,
    #[serde(
        rename = "lavishSessions",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub lavish_sessions: Option<Vec<FleetLavishSession>>,
    #[serde(
        rename = "tmuxSessions",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tmux_sessions: Option<Vec<FleetTmuxSession>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<GitGuardReport>,
    #[serde(
        rename = "activeBranches",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub active_branches: Option<Vec<String>>,
    #[serde(
        rename = "activePaths",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub active_paths: Option<Vec<String>>,
    #[serde(
        rename = "activeTaskSlugs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub active_task_slugs: Option<Vec<String>>,
}
impl FleetMachineSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.agent_id;
            crate::limits::check_max_length("FleetMachineSnapshot.agentId", v, 128)?;
        }
        {
            let v = &self.repos;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.task_slugs {
            crate::limits::check_max_items("FleetMachineSnapshot.taskSlugs", v.len(), 30)?;
        }
        if let Some(v) = &self.tmux_sessions {
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.guard {
            v.validate()?;
        }
        if let Some(v) = &self.active_branches {
            crate::limits::check_max_items("FleetMachineSnapshot.activeBranches", v.len(), 50)?;
            for v in v {
                crate::limits::check_max_length("FleetMachineSnapshot.activeBranches[]", v, 256)?;
            }
        }
        if let Some(v) = &self.active_paths {
            crate::limits::check_max_items("FleetMachineSnapshot.activePaths", v.len(), 50)?;
            for v in v {
                crate::limits::check_max_length("FleetMachineSnapshot.activePaths[]", v, 500)?;
            }
        }
        if let Some(v) = &self.active_task_slugs {
            crate::limits::check_max_items("FleetMachineSnapshot.activeTaskSlugs", v.len(), 30)?;
            for v in v {
                crate::limits::check_max_length("FleetMachineSnapshot.activeTaskSlugs[]", v, 40)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetOverlapWarningLevel {
    #[serde(rename = "line")]
    Line,
    #[serde(rename = "file")]
    File,
}

/// Exact result of git merging the lanes' snapshots (the fleet judge): conflict, auto (git merges it by itself) or incomplete (not fully checked, never clean). Absent when no judge has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetOverlapWarningVerdict {
    #[serde(rename = "conflict")]
    Conflict,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "incomplete")]
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetOverlapWarning {
    pub repo: String,
    pub path: String,
    pub machines: Vec<String>,
    pub local: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<FleetOverlapWarningLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(
        rename = "baseDiffers",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_differs: Option<bool>,
    /// Exact result of git merging the lanes' snapshots (the fleet judge): conflict, auto (git merges it by itself) or incomplete (not fully checked, never clean). Absent when no judge has answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<FleetOverlapWarningVerdict>,
}
impl FleetOverlapWarning {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLocalBranchSnapshot {
    pub repo: String,
    pub checkout: String,
    pub branch: String,
    pub ahead: i64,
    pub behind: i64,
    #[serde(rename = "sessionIds")]
    pub session_ids: Vec<String>,
    #[serde(
        rename = "pullRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request: Option<FleetPullRequest>,
}
impl FleetLocalBranchSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.branch;
            crate::limits::check_max_length("FleetLocalBranchSnapshot.branch", v, 255)?;
        }
        {
            let v = &self.session_ids;
            crate::limits::check_max_items("FleetLocalBranchSnapshot.sessionIds", v.len(), 50)?;
            for v in v {
                crate::limits::check_max_length("FleetLocalBranchSnapshot.sessionIds[]", v, 256)?;
            }
        }
        if let Some(v) = &self.pull_request {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetBranchAnalysisModulesItem {
    pub name: String,
    pub count: i64,
}
impl FleetBranchAnalysisModulesItem {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.name;
            crate::limits::check_max_length("FleetBranchAnalysisModulesItem.name", v, 120)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetBranchOverlap {
    pub branch: String,
    pub files: Vec<String>,
    #[serde(rename = "mergeClean", deserialize_with = "Option::deserialize")]
    pub merge_clean: Option<bool>,
}
impl FleetBranchOverlap {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.branch;
            crate::limits::check_max_length("FleetBranchOverlap.branch", v, 255)?;
        }
        {
            let v = &self.files;
            crate::limits::check_max_items("FleetBranchOverlap.files", v.len(), 20)?;
            for v in v {
                crate::limits::check_max_length("FleetBranchOverlap.files[]", v, 500)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetBranchAnalysis {
    pub id: String,
    pub repo: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "changedFileCount")]
    pub changed_file_count: i64,
    pub modules: Vec<FleetBranchAnalysisModulesItem>,
    #[serde(rename = "changedFiles")]
    pub changed_files: Vec<String>,
    pub overlaps: Vec<FleetBranchOverlap>,
    pub suggestion: String,
}
impl FleetBranchAnalysis {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.id;
            crate::limits::check_max_length("FleetBranchAnalysis.id", v, 600)?;
        }
        {
            let v = &self.repo;
            crate::limits::check_max_length("FleetBranchAnalysis.repo", v, 300)?;
        }
        {
            let v = &self.branch;
            crate::limits::check_max_length("FleetBranchAnalysis.branch", v, 255)?;
        }
        if let Some(v) = &self.checkout {
            crate::limits::check_max_length("FleetBranchAnalysis.checkout", v, 500)?;
        }
        if let Some(v) = &self.machine {
            crate::limits::check_max_length("FleetBranchAnalysis.machine", v, 128)?;
        }
        if let Some(v) = &self.path {
            crate::limits::check_max_length("FleetBranchAnalysis.path", v, 500)?;
        }
        {
            let v = &self.modules;
            crate::limits::check_max_items("FleetBranchAnalysis.modules", v.len(), 3)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.changed_files;
            crate::limits::check_max_items("FleetBranchAnalysis.changedFiles", v.len(), 40)?;
            for v in v {
                crate::limits::check_max_length("FleetBranchAnalysis.changedFiles[]", v, 500)?;
            }
        }
        {
            let v = &self.overlaps;
            crate::limits::check_max_items("FleetBranchAnalysis.overlaps", v.len(), 12)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.suggestion;
            crate::limits::check_max_length("FleetBranchAnalysis.suggestion", v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetSnapshotMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machines: Vec<FleetMachineSnapshot>,
    pub overlaps: Vec<FleetOverlapWarning>,
    #[serde(rename = "hubError", default, skip_serializing_if = "Option::is_none")]
    pub hub_error: Option<String>,
    #[serde(
        rename = "localGuard",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_guard: Option<GitGuardReport>,
    #[serde(
        rename = "localActiveBranches",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_active_branches: Option<Vec<String>>,
    #[serde(
        rename = "localActivePaths",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_active_paths: Option<Vec<String>>,
    #[serde(
        rename = "localBranches",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_branches: Option<Vec<FleetLocalBranchSnapshot>>,
    #[serde(
        rename = "branchAnalyses",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub branch_analyses: Option<Vec<FleetBranchAnalysis>>,
    #[serde(
        rename = "branchAnalysisPending",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub branch_analysis_pending: Option<bool>,
}
impl FleetSnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.machines;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.hub_error {
            crate::limits::check_max_length("FleetSnapshotMessage.hubError", v, 300)?;
        }
        if let Some(v) = &self.local_guard {
            v.validate()?;
        }
        if let Some(v) = &self.local_active_branches {
            crate::limits::check_max_items(
                "FleetSnapshotMessage.localActiveBranches",
                v.len(),
                50,
            )?;
            for v in v {
                crate::limits::check_max_length(
                    "FleetSnapshotMessage.localActiveBranches[]",
                    v,
                    256,
                )?;
            }
        }
        if let Some(v) = &self.local_active_paths {
            crate::limits::check_max_items("FleetSnapshotMessage.localActivePaths", v.len(), 50)?;
            for v in v {
                crate::limits::check_max_length("FleetSnapshotMessage.localActivePaths[]", v, 500)?;
            }
        }
        if let Some(v) = &self.local_branches {
            crate::limits::check_max_items("FleetSnapshotMessage.localBranches", v.len(), 100)?;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.branch_analyses {
            crate::limits::check_max_items("FleetSnapshotMessage.branchAnalyses", v.len(), 24)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetCommandResultCode {
    #[serde(rename = "forbidden")]
    Forbidden,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "success")]
    Success,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCommandResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    pub code: FleetCommandResultCode,
    /// Vietnamese refusal or failure reason when ok is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl FleetCommandResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTerminalOpenedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Id for the existing `/terminal/:agentId` socket.
    #[serde(rename = "terminalId")]
    pub terminal_id: i64,
}
impl FleetTerminalOpenedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTaskCreatedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
}
impl FleetTaskCreatedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTaskCleanedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
}
impl FleetTaskCleanedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLavishOpenedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// http://127.0.0.1:<local port>/session/<key>
    pub url: String,
}
impl FleetLavishOpenedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetDiffMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub path: String,
    pub text: String,
    pub truncated: bool,
}
impl FleetDiffMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The tmux scrollback of one session (escape sequences kept); when truncated the oldest lines were cut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetHistoryMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
    pub text: String,
    pub truncated: bool,
}
impl FleetHistoryMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetCommandVerb {
    #[serde(rename = "snapshot-push")]
    SnapshotPush,
    #[serde(rename = "clean-worktree")]
    CleanWorktree,
    #[serde(rename = "run-tests")]
    RunTests,
    #[serde(rename = "staging-sync")]
    StagingSync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetCommandState {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "delivered")]
    Delivered,
    #[serde(rename = "success")]
    Success,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "refused")]
    Refused,
    #[serde(rename = "expired")]
    Expired,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCommandRow {
    pub id: String,
    pub machine: String,
    pub verb: FleetCommandVerb,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub state: FleetCommandState,
    #[serde(rename = "createdAt")]
    pub created_at: f64,
    #[serde(
        rename = "finishedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub finished_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
impl FleetCommandRow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The hub's recent remote commands, newest first, with the machine's own answer once it ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCommandHistoryMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub commands: Vec<FleetCommandRow>,
}
impl FleetCommandHistoryMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupItem {
    pub machine: String,
    pub repo: String,
    pub path: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    pub dirty: f64,
    pub unpushed: f64,
    #[serde(rename = "backedUp")]
    pub backed_up: bool,
    pub prunable: bool,
    #[serde(rename = "idleDays")]
    pub idle_days: f64,
    pub reason: String,
}
impl FleetCleanupItem {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The cloud checkouts sorted for cleanup. Nothing is removed until the user ticks items and starts it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupPlanMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub staging: Vec<FleetCleanupItem>,
    pub junk: Vec<FleetCleanupItem>,
    pub kept: Vec<FleetCleanupItem>,
}
impl FleetCleanupPlanMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetCleanupProgressMessageStep {
    #[serde(rename = "backup")]
    Backup,
    #[serde(rename = "tests")]
    Tests,
    #[serde(rename = "staging")]
    Staging,
    #[serde(rename = "readback")]
    Readback,
    #[serde(rename = "clean")]
    Clean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetCleanupProgressMessageStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "skipped")]
    Skipped,
}

/// One step of a running cleanup for one checkout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupProgressMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub step: FleetCleanupProgressMessageStep,
    pub machine: String,
    pub path: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "::serde_with::rust::double_option"
    )]
    pub branch: Option<Option<String>>,
    pub status: FleetCleanupProgressMessageStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
impl FleetCleanupProgressMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The end of a cleanup run. When refused is set nothing was queued.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupDoneMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    pub staged: f64,
    pub cleaned: f64,
    pub failed: f64,
    pub skipped: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}
impl FleetCleanupDoneMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// What the link shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShareInfoKind {
    #[serde(rename = "cloud")]
    Cloud,
    #[serde(rename = "company")]
    Company,
    #[serde(rename = "herdr")]
    Herdr,
}

/// One live view-only link. `token` is the secret in the link's URL; the client builds the URL from its own origin, so it works through whatever address the board was opened on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareInfo {
    pub token: String,
    /// What the link shows.
    pub kind: ShareInfoKind,
    pub label: String,
    /// Epoch milliseconds.
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// Epoch milliseconds.
    #[serde(rename = "expiresAt")]
    pub expires_at: i64,
}
impl ShareInfo {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.token;
            crate::limits::check_max_length("ShareInfo.token", v, 64)?;
        }
        {
            let v = &self.label;
            crate::limits::check_max_length("ShareInfo.label", v, 200)?;
        }
        Ok(())
    }
}

/// The answer to every share command, always carrying the live links after the command ran. `token` names the link a shareCreate just made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    /// Vietnamese reason when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    pub shares: Vec<ShareInfo>,
}
impl ShareResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.token {
            crate::limits::check_max_length("ShareResultMessage.token", v, 64)?;
        }
        {
            let v = &self.shares;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectTreeNodeKind {
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
    #[serde(rename = "group")]
    Group,
    #[serde(rename = "repository")]
    Repository,
    #[serde(rename = "checkout")]
    Checkout,
    #[serde(rename = "file-agg")]
    FileAgg,
    #[serde(rename = "session")]
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectTreeEngine {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "thinkrail")]
    Thinkrail,
    #[serde(rename = "herdr")]
    Herdr,
    #[serde(rename = "board")]
    Board,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectTreeAgentKind {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "thinkrail")]
    Thinkrail,
    #[serde(rename = "sub")]
    Sub,
    #[serde(rename = "herdr")]
    Herdr,
    #[serde(rename = "board")]
    Board,
}

/// Session rows: the agent's own todo list as its transcript last wrote it (omp todo, Claude Code TodoWrite). Absent when the agent kept no todo list. It is what the agent says, not a check of the work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTreeNodeProgress {
    pub done: i64,
    pub total: i64,
    /// The task in progress, or else the next pending one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// The first blocked task and its reason, joined by a colon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}
impl ProjectTreeNodeProgress {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.current {
            crate::limits::check_max_length("ProjectTreeNodeProgress.current", v, 400)?;
        }
        if let Some(v) = &self.blocked {
            crate::limits::check_max_length("ProjectTreeNodeProgress.blocked", v, 800)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTreeNode {
    pub id: String,
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub kind: ProjectTreeNodeKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<ProjectTreeEngine>,
    #[serde(rename = "agentKind", default, skip_serializing_if = "Option::is_none")]
    pub agent_kind: Option<ProjectTreeAgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Session rows: the board session behind this omp session, when one of the open folders runs it. Clicking the row opens that board session.
    #[serde(
        rename = "boardSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub board_session_id: Option<String>,
    /// Session rows: the session that spawned this one (a subagent's main session), when the ledger links them. The sidebar nests the row under that session.
    #[serde(
        rename = "parentSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub parent_session_id: Option<String>,
    /// Session rows: the herdr pane the session runs in, when herdr reports the same session. Clicking the row opens that pane's terminal.
    #[serde(
        rename = "herdrPaneId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub herdr_pane_id: Option<String>,
    /// Session rows: the checkouts the session edited in the last few hours, newest first, from the ledger. A session at a folder's root works across repos; its changes open in the newest of these that has uncommitted lines.
    #[serde(
        rename = "editCheckouts",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub edit_checkouts: Option<Vec<String>>,
    /// Session rows: the agent's own todo list as its transcript last wrote it (omp todo, Claude Code TodoWrite). Absent when the agent kept no todo list. It is what the agent says, not a check of the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<ProjectTreeNodeProgress>,
    /// Session rows: the first message the user typed in the session's transcript (omp, Claude Code), whitespace collapsed and clipped. What the session was asked to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// Session rows: the newest message the user typed, when it is not the first one.
    #[serde(
        rename = "lastRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_request: Option<String>,
    /// Session rows: the user's newest messages in the transcript, newest first, at most five; the hover card lists them.
    #[serde(
        rename = "recentRequests",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub recent_requests: Option<Vec<String>>,
    /// Session rows: the error that cut the agent's last turn off (a usage limit, a lost connection), while no agent answer has followed it. Absent for a turn that ended normally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<String>,
    /// Session rows: when the session stopped, for a sleeping herdr pane the moment it was put to sleep, for an ended one (state ended, kept for a day) the moment it exited. The sidebar lists the latest of these first.
    #[serde(rename = "stoppedAt", default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    /// Session rows: the agent's newest answer with text in it (no tool call, no subagent line, no API error), clipped. What it reported having done; the stopped-session card shows it.
    #[serde(rename = "lastReply", default, skip_serializing_if = "Option::is_none")]
    pub last_reply: Option<String>,
    /// Herdr pane rows: the agent's own session id, the one it reported or the uuid its transcript file is named after. A ledger row's sessionId is that id already.
    #[serde(
        rename = "transcriptId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub transcript_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletions: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap: Option<bool>,
    #[serde(
        rename = "overlappingWorktrees",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub overlapping_worktrees: Option<Vec<String>>,
    #[serde(
        rename = "pendingWork",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pending_work: Option<bool>,
}
impl ProjectTreeNode {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.id;
            crate::limits::check_max_length("ProjectTreeNode.id", v, 1024)?;
        }
        if let Some(v) = &self.parent_id {
            crate::limits::check_max_length("ProjectTreeNode.parentId", v, 1024)?;
        }
        if let Some(v) = &self.progress {
            v.validate()?;
        }
        if let Some(v) = &self.request {
            crate::limits::check_max_length("ProjectTreeNode.request", v, 300)?;
        }
        if let Some(v) = &self.last_request {
            crate::limits::check_max_length("ProjectTreeNode.lastRequest", v, 300)?;
        }
        if let Some(v) = &self.recent_requests {
            crate::limits::check_max_items("ProjectTreeNode.recentRequests", v.len(), 5)?;
            for v in v {
                crate::limits::check_max_length("ProjectTreeNode.recentRequests[]", v, 300)?;
            }
        }
        if let Some(v) = &self.interrupted {
            crate::limits::check_max_length("ProjectTreeNode.interrupted", v, 300)?;
        }
        if let Some(v) = &self.last_reply {
            crate::limits::check_max_length("ProjectTreeNode.lastReply", v, 1200)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTreeSnapshotMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub nodes: Vec<ProjectTreeNode>,
    /// True for the quick folders-and-sessions snapshot sent before the git scan ends: repos, worktrees and files are not known yet. The full snapshot follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
}
impl ProjectTreeSnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.nodes;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// The answer to projectStoppedRequest: session nodes in the `ended` or sleeping state, each with `stoppedAt`, newest first. `nextCursor` is absent on the last page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectStoppedPageMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    /// Vietnamese reason when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub items: Vec<ProjectTreeNode>,
    #[serde(
        rename = "nextCursor",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub next_cursor: Option<String>,
    /// How many sessions match the query over all pages.
    pub total: i64,
}
impl ProjectStoppedPageMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.items;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.next_cursor {
            crate::limits::check_max_length("ProjectStoppedPageMessage.nextCursor", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectDiffMessageScope {
    #[serde(rename = "uncommitted")]
    Uncommitted,
    #[serde(rename = "branch")]
    Branch,
    #[serde(rename = "commit")]
    Commit,
    #[serde(rename = "compare")]
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectDiffFileStatus {
    #[serde(rename = "added")]
    Added,
    #[serde(rename = "modified")]
    Modified,
    #[serde(rename = "deleted")]
    Deleted,
    #[serde(rename = "renamed")]
    Renamed,
    #[serde(rename = "copied")]
    Copied,
    #[serde(rename = "binary")]
    Binary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDiffHunk {
    pub header: String,
    /// Unified diff hunk lines, including +/- status markers.
    pub content: String,
}
impl ProjectDiffHunk {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDiffFile {
    pub path: String,
    #[serde(rename = "oldPath", default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: ProjectDiffFileStatus,
    pub additions: i64,
    pub deletions: i64,
    pub author: String,
    pub hunks: Vec<ProjectDiffHunk>,
}
impl ProjectDiffFile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDiffMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub checkout: String,
    pub scope: ProjectDiffMessageScope,
    pub sha: String,
    pub files: Vec<ProjectDiffFile>,
    pub truncated: bool,
    /// Vietnamese refusal or failure reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl ProjectDiffMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsValuesEngineLeader {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsValuesEngineJudge {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsValuesEngineWorker {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectPrepareScript {
    pub argv: Vec<String>,
    #[serde(rename = "timeoutMs")]
    pub timeout_ms: i64,
}
impl ProjectPrepareScript {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.argv;
            crate::limits::check_max_items("ProjectPrepareScript.argv", v.len(), 64)?;
            for v in v {
                crate::limits::check_max_length("ProjectPrepareScript.argv[]", v, 4096)?;
            }
        }
        {
            let v = &self.timeout_ms;
            crate::limits::check_max_int("ProjectPrepareScript.timeoutMs", *v, 3600000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsValues {
    #[serde(
        rename = "engineLeader",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_leader: Option<ProjectSettingsValuesEngineLeader>,
    #[serde(
        rename = "engineJudge",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_judge: Option<ProjectSettingsValuesEngineJudge>,
    #[serde(
        rename = "engineWorker",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_worker: Option<ProjectSettingsValuesEngineWorker>,
    #[serde(
        rename = "claudeModelLeader",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_model_leader: Option<String>,
    #[serde(
        rename = "claudeModelJudge",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_model_judge: Option<String>,
    #[serde(
        rename = "maxParallel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_parallel: Option<i64>,
    #[serde(
        rename = "maxPerRepo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_per_repo: Option<i64>,
    #[serde(
        rename = "minFreeDiskGb",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub min_free_disk_gb: Option<f64>,
    #[serde(
        rename = "maxClaudeRuns",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_claude_runs: Option<i64>,
    #[serde(
        rename = "maxAgyRuns",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_agy_runs: Option<i64>,
    #[serde(
        rename = "worktreePrepare",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_prepare: Option<ProjectPrepareScript>,
}
impl ProjectSettingsValues {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.claude_model_leader {
            crate::limits::check_max_length("ProjectSettingsValues.claudeModelLeader", v, 256)?;
        }
        if let Some(v) = &self.claude_model_judge {
            crate::limits::check_max_length("ProjectSettingsValues.claudeModelJudge", v, 256)?;
        }
        if let Some(v) = &self.max_parallel {
            crate::limits::check_max_int("ProjectSettingsValues.maxParallel", *v, 24)?;
        }
        if let Some(v) = &self.max_per_repo {
            crate::limits::check_max_int("ProjectSettingsValues.maxPerRepo", *v, 8)?;
        }
        if let Some(v) = &self.min_free_disk_gb {
            crate::limits::check_max_num("ProjectSettingsValues.minFreeDiskGb", *v, 500.0)?;
        }
        if let Some(v) = &self.max_claude_runs {
            crate::limits::check_max_int("ProjectSettingsValues.maxClaudeRuns", *v, 4)?;
        }
        if let Some(v) = &self.max_agy_runs {
            crate::limits::check_max_int("ProjectSettingsValues.maxAgyRuns", *v, 4)?;
        }
        if let Some(v) = &self.worktree_prepare {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesEngineLeader {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesEngineJudge {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesEngineWorker {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesClaudeModelLeader {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesClaudeModelJudge {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesMaxParallel {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesMaxPerRepo {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesMinFreeDiskGb {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesMaxClaudeRuns {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesMaxAgyRuns {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSourcesWorktreePrepare {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsSources {
    #[serde(
        rename = "engineLeader",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_leader: Option<ProjectSettingsSourcesEngineLeader>,
    #[serde(
        rename = "engineJudge",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_judge: Option<ProjectSettingsSourcesEngineJudge>,
    #[serde(
        rename = "engineWorker",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub engine_worker: Option<ProjectSettingsSourcesEngineWorker>,
    #[serde(
        rename = "claudeModelLeader",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_model_leader: Option<ProjectSettingsSourcesClaudeModelLeader>,
    #[serde(
        rename = "claudeModelJudge",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_model_judge: Option<ProjectSettingsSourcesClaudeModelJudge>,
    #[serde(
        rename = "maxParallel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_parallel: Option<ProjectSettingsSourcesMaxParallel>,
    #[serde(
        rename = "maxPerRepo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_per_repo: Option<ProjectSettingsSourcesMaxPerRepo>,
    #[serde(
        rename = "minFreeDiskGb",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub min_free_disk_gb: Option<ProjectSettingsSourcesMinFreeDiskGb>,
    #[serde(
        rename = "maxClaudeRuns",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_claude_runs: Option<ProjectSettingsSourcesMaxClaudeRuns>,
    #[serde(
        rename = "maxAgyRuns",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_agy_runs: Option<ProjectSettingsSourcesMaxAgyRuns>,
    #[serde(
        rename = "worktreePrepare",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_prepare: Option<ProjectSettingsSourcesWorktreePrepare>,
}
impl ProjectSettingsSources {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId", default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub values: ProjectSettingsValues,
    pub sources: ProjectSettingsSources,
}
impl ProjectSettingsMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.values;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectCommandResultMessageCommand {
    #[serde(rename = "create")]
    Create,
    #[serde(rename = "update")]
    Update,
    #[serde(rename = "delete")]
    Delete,
    #[serde(rename = "move")]
    Move,
    #[serde(rename = "comment")]
    Comment,
    #[serde(rename = "settingsSet")]
    SettingsSet,
    #[serde(rename = "settingsClear")]
    SettingsClear,
    #[serde(rename = "stop")]
    Stop,
    #[serde(rename = "wake")]
    Wake,
    #[serde(rename = "imageSave")]
    ImageSave,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCommandResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub command: ProjectCommandResultMessageCommand,
    pub ok: bool,
    #[serde(rename = "nodeId", default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    /// Wake only, the herdr pane the reopened session runs in.
    #[serde(rename = "paneId", default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// Wake only, the board chat the reopened omp session runs as.
    #[serde(
        rename = "boardSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub board_session_id: Option<String>,
    /// Wake only, the board folder holding that board chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Vietnamese refusal or failure reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl ProjectCommandResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSessionStartResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub ok: bool,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    /// Vietnamese refusal or failure reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl ProjectSessionStartResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSessionProgressMessageStage {
    #[serde(rename = "worktree")]
    Worktree,
    #[serde(rename = "setup")]
    Setup,
    #[serde(rename = "launch")]
    Launch,
}

/// A new session's start entered a stage; sent before its projectSessionStartResult so the board can show where a slow start is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSessionProgressMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub stage: ProjectSessionProgressMessageStage,
}
impl ProjectSessionProgressMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectImageSavedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Absolute path of the saved image.
    pub path: String,
}
impl ProjectImageSavedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMergePreviewResultMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub repo: String,
    #[serde(rename = "branchA")]
    pub branch_a: String,
    #[serde(rename = "branchB")]
    pub branch_b: String,
    pub clean: bool,
    pub conflicts: Vec<String>,
    /// Vietnamese refusal or failure reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl ProjectMergePreviewResultMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareSideDirtyFilesItem {
    pub path: String,
    pub status: String,
}
impl ProjectBranchCompareSideDirtyFilesItem {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareSide {
    pub branch: String,
    pub head: String,
    #[serde(rename = "lastCommitAt", deserialize_with = "Option::deserialize")]
    pub last_commit_at: Option<String>,
    #[serde(rename = "lastCommitSubject", deserialize_with = "Option::deserialize")]
    pub last_commit_subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    #[serde(rename = "dirtyFiles")]
    pub dirty_files: Vec<ProjectBranchCompareSideDirtyFilesItem>,
}
impl ProjectBranchCompareSide {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCommit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub at: String,
}
impl ProjectBranchCommit {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareFile {
    pub path: String,
    #[serde(rename = "inA")]
    pub in_a: bool,
    #[serde(rename = "inB")]
    pub in_b: bool,
    pub conflict: bool,
}
impl ProjectBranchCompareFile {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchConflictHunk {
    pub line: i64,
    pub ours: String,
    pub theirs: String,
}
impl ProjectBranchConflictHunk {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareConflict {
    pub file: String,
    pub hunks: Vec<ProjectBranchConflictHunk>,
}
impl ProjectBranchCompareConflict {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub repo: String,
    #[serde(rename = "branchA")]
    pub branch_a: String,
    #[serde(rename = "branchB")]
    pub branch_b: String,
    pub a: ProjectBranchCompareSide,
    pub b: ProjectBranchCompareSide,
    #[serde(rename = "mergeBase", deserialize_with = "Option::deserialize")]
    pub merge_base: Option<String>,
    #[serde(rename = "onlyA")]
    pub only_a: Vec<ProjectBranchCommit>,
    #[serde(rename = "onlyB")]
    pub only_b: Vec<ProjectBranchCommit>,
    #[serde(rename = "commitsTruncated")]
    pub commits_truncated: bool,
    pub files: Vec<ProjectBranchCompareFile>,
    #[serde(rename = "mergeClean")]
    pub merge_clean: bool,
    pub conflicts: Vec<ProjectBranchCompareConflict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl ProjectBranchCompareMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryClaudeRoleSource {
    #[serde(rename = "builtin")]
    Builtin,
    #[serde(rename = "user")]
    User,
    #[serde(rename = "plugin")]
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryClaudeRole {
    pub id: String,
    pub name: String,
    pub source: LibraryClaudeRoleSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    pub description: String,
    pub model: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub effort: Option<String>,
    #[serde(rename = "writesFiles")]
    pub writes_files: bool,
    pub editable: bool,
    pub enabled: bool,
    pub overridden: bool,
}
impl LibraryClaudeRole {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryClaudeRolesSnapshot {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub roles: Vec<LibraryClaudeRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibraryClaudeRolesSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryAccountTool {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "omp")]
    Omp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryCredential {
    pub provider: String,
    #[serde(rename = "credentialType")]
    pub credential_type: String,
    pub disabled: bool,
    #[serde(
        rename = "disabledCause",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub disabled_cause: Option<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
    #[serde(
        rename = "blockedUntilMs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub blocked_until_ms: Option<f64>,
}
impl LibraryCredential {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryAccount {
    pub tool: LibraryAccountTool,
    #[serde(rename = "loggedIn")]
    pub logged_in: bool,
    #[serde(
        rename = "authMethod",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub auth_method: Option<String>,
    #[serde(
        rename = "subscriptionType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub subscription_type: Option<String>,
    #[serde(rename = "orgName", default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(
        rename = "modelCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub model_count: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credentials: Option<Vec<LibraryCredential>>,
    #[serde(rename = "updatedAt", default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Vietnamese reason when this source could not be read; other sources stay independent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibraryAccount {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryAccountsSnapshot {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub accounts: Vec<LibraryAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibraryAccountsSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillToolsItem {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agents")]
    Agents,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillClaudeMode {
    #[serde(rename = "on")]
    On,
    #[serde(rename = "name-only")]
    NameOnly,
    #[serde(rename = "user-invocable-only")]
    UserInvocableOnly,
    #[serde(rename = "off")]
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillPreferredSource {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agents")]
    Agents,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillSourceTool {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agents")]
    Agents,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkillSource {
    pub id: String,
    pub tool: LibrarySkillSourceTool,
    pub location: String,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    #[serde(rename = "lineCount")]
    pub line_count: i64,
    pub ignored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}
impl LibrarySkillSource {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillIgnoredToolsItem {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agents")]
    Agents,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tools: Vec<LibrarySkillToolsItem>,
    #[serde(rename = "claudeMode")]
    pub claude_mode: LibrarySkillClaudeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(
        rename = "preferredSource",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub preferred_source: Option<LibrarySkillPreferredSource>,
    #[serde(
        rename = "preferredSourceId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub preferred_source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<LibrarySkillSource>>,
    #[serde(
        rename = "ignoredTools",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ignored_tools: Option<Vec<LibrarySkillIgnoredToolsItem>>,
    #[serde(
        rename = "hasContentDifferences",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub has_content_differences: Option<bool>,
}
impl LibrarySkill {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkillsSnapshot {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub skills: Vec<LibrarySkill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibrarySkillsSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryMcpServerToolsItem {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryMcpServerTransport {
    #[serde(rename = "stdio")]
    Stdio,
    #[serde(rename = "http")]
    Http,
    #[serde(rename = "sse")]
    Sse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryMcpServerStatus {
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "unchecked")]
    Unchecked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryMcpServer {
    pub name: String,
    pub tools: Vec<LibraryMcpServerToolsItem>,
    pub transport: LibraryMcpServerTransport,
    #[serde(
        rename = "commandName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub command_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    pub status: LibraryMcpServerStatus,
}
impl LibraryMcpServer {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryMcpSnapshot {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub servers: Vec<LibraryMcpServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibraryMcpSnapshot {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryStorageSearchResultKind {
    #[serde(rename = "workItems")]
    WorkItems,
    #[serde(rename = "sessions")]
    Sessions,
    #[serde(rename = "openViking")]
    OpenViking,
    #[serde(rename = "proofs")]
    Proofs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryStorageResultKind {
    #[serde(rename = "workItems")]
    WorkItems,
    #[serde(rename = "sessions")]
    Sessions,
    #[serde(rename = "openViking")]
    OpenViking,
    #[serde(rename = "proofs")]
    Proofs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryStorageResult {
    pub id: String,
    pub kind: LibraryStorageResultKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(
        rename = "editedFileCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub edited_file_count: Option<i64>,
    #[serde(
        rename = "transcriptPath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub transcript_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(rename = "proofUrl", default, skip_serializing_if = "Option::is_none")]
    pub proof_url: Option<String>,
    #[serde(rename = "mediaType", default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}
impl LibraryStorageResult {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryStorageSearchResult {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: LibraryStorageSearchResultKind,
    pub results: Vec<LibraryStorageResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibraryStorageSearchResult {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkillPreview {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub id: String,
    #[serde(rename = "sourceId", default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub content: String,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl LibrarySkillPreview {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.source_id {
            crate::limits::check_max_length("LibrarySkillPreview.sourceId", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryCommandResultCommand {
    #[serde(rename = "restoreWorkItem")]
    RestoreWorkItem,
    #[serde(rename = "login")]
    Login,
    #[serde(rename = "checkMcp")]
    CheckMcp,
    #[serde(rename = "setClaudeRole")]
    SetClaudeRole,
    #[serde(rename = "setSkillMode")]
    SetSkillMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryCommandResult {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub command: LibraryCommandResultCommand,
    pub ok: bool,
    /// Vietnamese refusal or failure reason when ok is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}
impl LibraryCommandResult {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalAttachedMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    /// Controller lease; the last attach for a session wins.
    #[serde(rename = "leaseId")]
    pub lease_id: String,
    pub cols: i64,
    pub rows: i64,
}
impl TerminalAttachedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalSnapshotMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub seq: i64,
    /// Base64 serialized framebuffer, replayed on reattach.
    pub data: String,
}
impl TerminalSnapshotMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalDataMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub seq: i64,
    /// Base64-encoded bytes exactly as the PTY produced them.
    pub data: String,
}
impl TerminalDataMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalClosedMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub seq: i64,
    pub reason: String,
}
impl TerminalClosedMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Client signals it's ready to receive state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebviewReady {}
impl WebviewReady {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Launch a new Claude agent in a new terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchAgent {
    /// Path of the Directory to launch into.
    #[serde(
        rename = "directoryPath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub directory_path: Option<String>,
}
impl LaunchAgent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Focus an agent's terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusAgent {
    pub id: i64,
}
impl FocusAgent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Close (dismiss) an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloseAgent {
    pub id: i64,
}
impl CloseAgent {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Required seat assignment payload sent in `saveAgentSeats`. `seatId` may be
/// null when the agent is unseated (left their chair). All other fields required.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatAssignment {
    pub palette: i64,
    #[serde(rename = "hueShift")]
    pub hue_shift: i64,
    #[serde(rename = "seatId", deserialize_with = "Option::deserialize")]
    pub seat_id: Option<String>,
}
impl SeatAssignment {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Persist seat assignments for current agents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveAgentSeats {
    /// Map of agent ID (string) to seat assignment.
    pub seats: std::collections::BTreeMap<String, SeatAssignment>,
}
impl SaveAgentSeats {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Save the office layout to ~/.pixel-agents/layout.json.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveLayout {
    /// Opaque layout object; format owned by the rendering layer.
    pub layout: serde_json::Map<String, serde_json::Value>,
}
impl SaveLayout {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSoundEnabled {
    pub enabled: bool,
}
impl SetSoundEnabled {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetLastSeenVersion {
    pub version: String,
}
impl SetLastSeenVersion {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAlwaysShowLabels {
    pub enabled: bool,
}
impl SetAlwaysShowLabels {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Toggle translucent rendering for headless agents (adopted sessions with no terminal to focus).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGhostHeadlessAgents {
    pub enabled: bool,
}
impl SetGhostHeadlessAgents {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHooksEnabled {
    /// The hook provider being toggled (HookProvider.id). The client echoes the id of the hooksStatus row the checkbox renders; it never originates one.
    #[serde(rename = "providerId")]
    pub provider_id: String,
    pub enabled: bool,
}
impl SetHooksEnabled {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The three consent outcomes. Receivers must treat any other value as a no-op: write nothing, ask again. (An exact notNow itself is a no-op only on a fresh ask — over an earlier answer it is a revision that undoes what that answer left behind.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HooksConsentChoice {
    #[serde(rename = "install")]
    Install,
    #[serde(rename = "notNow")]
    NotNow,
    #[serde(rename = "never")]
    Never,
}

/// The user's answer to `hooksConsentRequest` — an ABSOLUTE statement of
/// the state the user wants, revisable from the Intro's closing step. Only
/// an exact `install` grants consent and installs; only an exact `never`
/// records a durable decline and persists hooks-off (uninstalling first
/// when this provider's hooks are on disk from an earlier answer).
/// `notNow` writes nothing on a fresh ask, but over anything an EARLIER
/// answer left behind it reverts it — uninstalling a landed install,
/// clearing a recorded grant or decline — so the ask genuinely returns on
/// the next connect. Any unrecognized value writes NOTHING and the user is
/// asked again — a malformed choice must never be read as approval, a
/// durable decline, or an uninstall trigger. The server ignores this
/// message on unprivileged standalone connections, which were never sent
/// the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HooksConsentResponse {
    /// The provider this answer is about, echoed verbatim from the `hooksConsentRequest` that solicited it. An id naming no registered provider is treated exactly like a junk choice: write nothing.
    #[serde(rename = "providerId")]
    pub provider_id: String,
    /// The three consent outcomes. Receivers must treat any other value as a no-op: write nothing, ask again. (An exact notNow itself is a no-op only on a fresh ask — over an earlier answer it is a revision that undoes what that answer left behind.)
    pub choice: HooksConsentChoice,
}
impl HooksConsentResponse {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHooksInfoShown {}
impl SetHooksInfoShown {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWatchAllSessions {
    pub enabled: bool,
}
impl SetWatchAllSessions {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Trigger layout export via host-native save dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportLayout {}
impl ExportLayout {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Trigger layout import via host-native open dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportLayout {}
impl ImportLayout {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Open ~/.claude/projects in the OS file manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenSessionsFolder {}
impl OpenSessionsFolder {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Add an external asset directory. In VS Code the host shows a native directory picker and omits `path`; the standalone browser has no native picker, so it supplies an absolute `path` typed by the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddExternalAssetDirectory {
    /// Absolute directory path (standalone browser only; omitted in VS Code).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}
impl AddExternalAssetDirectory {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Remove an external asset directory by path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveExternalAssetDirectory {
    pub path: String,
}
impl RemoveExternalAssetDirectory {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Persist Directory-to-Area mappings for seat assignment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveAreaMappings {
    pub mappings: std::collections::BTreeMap<String, Vec<String>>,
}
impl SaveAreaMappings {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Toggle the Areas overlay (translucent rendering on top of the office).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetShowAreas {
    pub enabled: bool,
}
impl SetShowAreas {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Persist the host's skip-permissions posture. Applied host-side when building the launch command; never sent per launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBypassPermissions {
    pub enabled: bool,
}
impl SetBypassPermissions {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Persist whether the host's own Directories are listed. Answered with a `directoriesLoaded` broadcast of the list as it now stands. Hiding them only changes the list: agents launched in a host Directory are still named after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetShowHostDirectories {
    pub enabled: bool,
}
impl SetShowHostDirectories {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Add or edit a user-defined Directory. `previousPath` identifies the entry
/// being edited; absent means this is a new one.
///
/// The host expands a leading `~`, then requires the path to exist and to be
/// a directory. On success it rebroadcasts `directoriesLoaded`; on failure it
/// replies `directoryRejected` and persists nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveDirectory {
    /// Display name. Empty falls back to the path's basename.
    pub name: String,
    /// Filesystem path; a leading `~` is expanded host-side.
    pub path: String,
    /// Path of the entry being edited. Absent when adding.
    #[serde(
        rename = "previousPath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub previous_path: Option<String>,
}
impl SaveDirectory {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Delete a user-defined Directory. Agents already running in it are left untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveDirectory {
    pub path: String,
}
impl RemoveDirectory {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Ask the host for tappable path suggestions for the Directory modal; it replies `directorySuggestions` to this client only. Sent when the modal opens, so the list reflects the sessions on disk right then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestDirectorySuggestions {}
impl RequestDirectorySuggestions {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Request agent connection diagnostics (server responds with agentDiagnostics).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestDiagnostics {}
impl RequestDiagnostics {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySnapshotRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(
        rename = "includeDiagnostics",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub include_diagnostics: Option<bool>,
    /// Snapshot this folder only. Omitted, the answer covers the board's view.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanySnapshotRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanySnapshotRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubmitPromptInputDelivery {
    #[serde(rename = "prompt")]
    Prompt,
    #[serde(rename = "steer")]
    Steer,
    #[serde(rename = "follow_up")]
    FollowUp,
}

/// chat sends to the target session or opens a plain OMP session, like typing in omp; company hands the prompt to the Director workflow. Absent means company.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubmitPromptInputMode {
    #[serde(rename = "chat")]
    Chat,
    #[serde(rename = "company")]
    Company,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitPromptInput {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub text: String,
    #[serde(
        rename = "targetContractId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub target_contract_id: Option<String>,
    #[serde(
        rename = "targetSessionId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub target_session_id: Option<String>,
    pub delivery: SubmitPromptInputDelivery,
    /// chat sends to the target session or opens a plain OMP session, like typing in omp; company hands the prompt to the Director workflow. Absent means company.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<SubmitPromptInputMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<PromptAttachment>>,
}
impl SubmitPromptInput {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.text;
            crate::limits::check_max_length("SubmitPromptInput.text", v, 2097152)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPromptSubmitMessage {
    pub prompt: SubmitPromptInput,
    /// Folder to create the prompt in when no target session is named. Required then when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyPromptSubmitMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.prompt;
            v.validate()?;
        }
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanyPromptSubmitMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyContractDecisionMessageDecision {
    #[serde(rename = "approve")]
    Approve,
    #[serde(rename = "reject")]
    Reject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyContractDecisionMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "contractId")]
    pub contract_id: String,
    pub revision: i64,
    pub decision: CompanyContractDecisionMessageDecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
impl CompanyContractDecisionMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.note {
            crate::limits::check_max_length("CompanyContractDecisionMessage.note", v, 2000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionAnswer {
    #[serde(rename = "selectedIndices")]
    pub selected_indices: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "isOther")]
    pub is_other: bool,
}
impl QuestionAnswer {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuestionAnswerInputDecision {
    #[serde(rename = "approve_once")]
    ApproveOnce,
    #[serde(rename = "reject")]
    Reject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionAnswerInput {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "questionId")]
    pub question_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(
        rename = "actionDigest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub action_digest: Option<String>,
    pub answers: std::collections::BTreeMap<String, QuestionAnswer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<QuestionAnswerInputDecision>,
}
impl QuestionAnswerInput {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyQuestionAnswerMessage {
    pub answer: QuestionAnswerInput,
}
impl CompanyQuestionAnswerMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanySessionControlMessageAction {
    #[serde(rename = "pause")]
    Pause,
    #[serde(rename = "resume")]
    Resume,
    #[serde(rename = "kill")]
    Kill,
    #[serde(rename = "restart")]
    Restart,
    #[serde(rename = "archive")]
    Archive,
    #[serde(rename = "interrupt")]
    Interrupt,
    #[serde(rename = "delete")]
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionControlMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    pub action: CompanySessionControlMessageAction,
}
impl CompanySessionControlMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Withdraw a prompt that no Contract holds yet, and stop and delete the session planning it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPromptCancelMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "promptId")]
    pub prompt_id: String,
}
impl CompanyPromptCancelMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// List the OMP sessions saved for the active folder, like omp's /resume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyOmpSessionsRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder whose saved sessions are listed. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyOmpSessionsRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyOmpSessionsRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

/// Open a saved OMP session of the active folder as a chat session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionResumeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub file: String,
    /// Folder the saved session belongs to. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanySessionResumeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.file;
            crate::limits::check_max_length("CompanySessionResumeMessage.file", v, 4096)?;
        }
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanySessionResumeMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Make a folder the board's active folder, opening its Company if it is not open yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkspaceOpenMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
}
impl CompanyWorkspaceOpenMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("CompanyWorkspaceOpenMessage.path", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySettingsUpdateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder whose role profiles change. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    #[serde(rename = "roleProfiles")]
    pub role_profiles: std::collections::BTreeMap<String, RoleProfile>,
}
impl CompanySettingsUpdateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanySettingsUpdateMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyModelCatalogRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder whose model catalog answers. Omitted on a single-folder surface.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyModelCatalogRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyModelCatalogRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyArtifactRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder holding the artifact. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}
impl CompanyArtifactRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyArtifactRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        if let Some(v) = &self.limit {
            crate::limits::check_max_int("CompanyArtifactRequestMessage.limit", *v, 65536)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileListRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder to list. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    /// Workspace-relative directory path; '' is the workspace root.
    pub path: String,
}
impl CompanyFileListRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyFileListRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        {
            let v = &self.path;
            crate::limits::check_max_length("CompanyFileListRequestMessage.path", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFileReadRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder the file belongs to. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    /// Workspace-relative file path; never a client filesystem path.
    pub path: String,
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}
impl CompanyFileReadRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyFileReadRequestMessage.workspacePath",
                v,
                4096,
            )?;
        }
        {
            let v = &self.path;
            crate::limits::check_max_length("CompanyFileReadRequestMessage.path", v, 1024)?;
        }
        if let Some(v) = &self.limit {
            crate::limits::check_max_int("CompanyFileReadRequestMessage.limit", *v, 262144)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyAttachmentUploadMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder the attachment is stored in. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    #[serde(rename = "dataBase64")]
    pub data_base64: String,
}
impl CompanyAttachmentUploadMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length(
                "CompanyAttachmentUploadMessage.workspacePath",
                v,
                4096,
            )?;
        }
        {
            let v = &self.file_name;
            crate::limits::check_max_length("CompanyAttachmentUploadMessage.fileName", v, 512)?;
        }
        {
            let v = &self.media_type;
            crate::limits::check_max_length("CompanyAttachmentUploadMessage.mediaType", v, 255)?;
        }
        {
            let v = &self.data_base64;
            crate::limits::check_max_length(
                "CompanyAttachmentUploadMessage.dataBase64",
                v,
                8388608,
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionLogRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}
impl CompanySessionLogRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.limit {
            crate::limits::check_max_int("CompanySessionLogRequestMessage.limit", *v, 500)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionRenameMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub name: String,
}
impl CompanySessionRenameMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.name;
            crate::limits::check_max_length("CompanySessionRenameMessage.name", v, 60)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySessionInfoRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
}
impl CompanySessionInfoRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Open a new omp chat session in the workspace folder. Its process starts in a terminal the board can show at once; no prompt is sent. The command result carries the new session id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyChatNewMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Folder to create the chat in. Required when the server runs several folders.
    #[serde(
        rename = "workspacePath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub workspace_path: Option<String>,
}
impl CompanyChatNewMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.workspace_path {
            crate::limits::check_max_length("CompanyChatNewMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompanyViewModeMessageMode {
    #[serde(rename = "all")]
    All,
    #[serde(rename = "folder")]
    Folder,
}

/// Choose what the board shows. all sends every open folder's snapshot and updates, each tagged with its workspacePath; folder sends only the active folder, as before several folders existed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyViewModeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub mode: CompanyViewModeMessageMode,
}
impl CompanyViewModeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Open Windows' own folder dialog on the machine the server runs on and wait for the user. The verdict is a companyCommandResult: workspacePath names the canonical folder chosen, and is absent when the dialog was cancelled. Refused off Windows and while a dialog is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFolderPickMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl CompanyFolderPickMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Give a folder a display name, kept in the pixel-agents config and keyed by the folder's canonical path. An empty name removes it, so the folder shows its own name again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFolderNameMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
    pub name: String,
}
impl CompanyFolderNameMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("CompanyFolderNameMessage.path", v, 4096)?;
        }
        {
            let v = &self.name;
            crate::limits::check_max_length("CompanyFolderNameMessage.name", v, 80)?;
        }
        Ok(())
    }
}

/// Take a folder off the folder list. Its recent entry is dropped and, when it is open, its Company is stopped. Refused while that folder has working or waiting sessions. The path is taken as listed, so a folder that is already gone can still be removed from the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyFolderForgetMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
}
impl CompanyFolderForgetMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("CompanyFolderForgetMessage.path", v, 4096)?;
        }
        Ok(())
    }
}

/// Create one work item for an assignee and send it, or queue it while the assignee is busy. The same requestId twice creates nothing new. Refused when the herdr pane is not in the roster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemCreateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub text: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub assignee: WorkItemAssignee,
    /// P0 is the most urgent, P3 the least. A queued item for one agent is sent by priority first, then by creation order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    #[serde(rename = "dependsOn", default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    /// Canonical path of the repo or checkout the item works in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// Code areas this item edits, lowercase, such as web:src/app. Two running items may not share an area. Read-only agents take none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
    /// Name of the omp subagent that does the item, such as task, reviewer, or a custom agent. Absent means the default worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}
impl CompanyWorkItemCreateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemCreateMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.assignee;
            v.validate()?;
        }
        if let Some(v) = &self.priority {
            crate::limits::check_max_int("CompanyWorkItemCreateMessage.priority", *v, 3)?;
        }
        if let Some(v) = &self.acceptance {
            crate::limits::check_max_length("CompanyWorkItemCreateMessage.acceptance", v, 1000)?;
        }
        if let Some(v) = &self.depends_on {
            crate::limits::check_max_items("CompanyWorkItemCreateMessage.dependsOn", v.len(), 10)?;
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("CompanyWorkItemCreateMessage.repo", v, 4096)?;
        }
        if let Some(v) = &self.areas {
            crate::limits::check_max_items("CompanyWorkItemCreateMessage.areas", v.len(), 8)?;
            for v in v {
                crate::limits::check_max_length("CompanyWorkItemCreateMessage.areas[]", v, 120)?;
            }
        }
        if let Some(v) = &self.agent {
            crate::limits::check_max_length("CompanyWorkItemCreateMessage.agent", v, 64)?;
        }
        Ok(())
    }
}

/// Give an existing work item to another assignee and send it, or queue it there. Refused while the item is running or needs input, because its current assignee is still working on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemAssignMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub assignee: WorkItemAssignee,
    /// Canonical path of the repo the item moves to. Absent clears it, so the item runs in the folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// Code areas the item edits, lowercase. Absent clears them. Each assign sends the full set of fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
    /// Omp subagent name. Absent clears it and the item uses the default worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}
impl CompanyWorkItemAssignMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemAssignMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.assignee;
            v.validate()?;
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("CompanyWorkItemAssignMessage.repo", v, 4096)?;
        }
        if let Some(v) = &self.areas {
            crate::limits::check_max_items("CompanyWorkItemAssignMessage.areas", v.len(), 8)?;
            for v in v {
                crate::limits::check_max_length("CompanyWorkItemAssignMessage.areas[]", v, 120)?;
            }
        }
        if let Some(v) = &self.agent {
            crate::limits::check_max_length("CompanyWorkItemAssignMessage.agent", v, 64)?;
        }
        Ok(())
    }
}

/// Send one more prompt to the item's current assignee, queued when it is busy. Only for items in review or failed; the item runs again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemFollowUpMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
    pub text: String,
}
impl CompanyWorkItemFollowUpMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyWorkItemFollowUpMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkItemVerdict {
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
}

/// The user verdict on an item: done (Xong) or failed (Hỏng). Never sends anything to an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemMarkMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
    pub verdict: WorkItemVerdict,
}
impl CompanyWorkItemMarkMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemMarkMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Write/commit HANDOFF.md in a clean item worktree, then run fast-handoff. Refused if the worktree contains any uncommitted file or the item is running/queued.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemCloudPushMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
}
impl CompanyWorkItemCloudPushMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyWorkItemCloudPushMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

/// Retry the safe fast-forward pull of a finished cloud Issue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemCloudPullMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
}
impl CompanyWorkItemCloudPullMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyWorkItemCloudPullMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

/// Close an open handoff Issue that no work item holds, so it leaves the cloud lane. Its omp/issue-N branch stays on origin. Refused for an Issue the lane does not list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyCloudIssueCloseMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub issue: i64,
}
impl CompanyCloudIssueCloseMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyCloudIssueCloseMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

/// Remove a queued item that was never sent. Refused for any other status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemCancelMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
    /// Remove the card only: the item's worktree and branch stay on disk untouched. For a worktree that cannot be removed safely (uncommitted or unmerged work), so the board drops the card without losing any code.
    #[serde(
        rename = "keepWorktree",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub keep_worktree: Option<bool>,
}
impl CompanyWorkItemCancelMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemCancelMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Replace the list of items a queued item waits for. An empty list clears it. Refused for any other status, for an item that would wait on itself or close a loop, and for more than 10 items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemDependenciesMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<String>,
}
impl CompanyWorkItemDependenciesMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyWorkItemDependenciesMessage.workspacePath",
                v,
                4096,
            )?;
        }
        {
            let v = &self.depends_on;
            crate::limits::check_max_items(
                "CompanyWorkItemDependenciesMessage.dependsOn",
                v.len(),
                10,
            )?;
        }
        Ok(())
    }
}

/// Run the judge again on an item in review: after a judge turn was interrupted or failed, or once its conflicts cleared. Refused for any other status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemJudgeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
}
impl CompanyWorkItemJudgeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyWorkItemJudgeMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Remove the isolated worktree of a done item. Refused unless it has no uncommitted changes and its branch is merged into origin/main. Never forced, and it never touches another item's checkout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyWorkItemCleanWorktreeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    pub id: String,
}
impl CompanyWorkItemCleanWorktreeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanyWorkItemCleanWorktreeMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

/// Save the role note for a herdr pane or an omp session. An empty description clears the note. A new-session assignee is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyAgentRoleSetMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub agent: WorkItemAssignee,
    pub description: String,
}
impl CompanyAgentRoleSetMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanyAgentRoleSetMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.agent;
            v.validate()?;
        }
        {
            let v = &self.description;
            crate::limits::check_max_length("CompanyAgentRoleSetMessage.description", v, 1000)?;
        }
        Ok(())
    }
}

/// Save the folder's squad settings. The same requestId twice saves nothing new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadSettingsSetMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    /// Per-folder limits and CLI choices for the squad scheduler. maxParallel caps running work items in the folder. maxPerRepo caps running work items in one repo. maxSquadSessions caps the omp sessions the squad opens. minFreeRamGb is the free memory needed before opening one. minFreeDiskGb is the free space needed before creating a worktree. engineLeader, engineJudge, and engineWorker select a CLI independently for leader, judge, and automatic worker runs. All three default to omp. autoJudge is read by the judge in a later phase. autoApproveNext approves a leader's proposal by itself, the first one of a run included, when it has no completeness warning.
    pub settings: SquadSettings,
}
impl CompanySquadSettingsSetMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanySquadSettingsSetMessage.workspacePath",
                v,
                4096,
            )?;
        }
        {
            let v = &self.settings;
            v.validate()?;
        }
        Ok(())
    }
}

/// Start a squad run: one leader turn proposes assignments for the folder's team. Nothing reaches any agent until the user approves a proposal. The same requestId twice starts nothing new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A review item of this folder, for "Hỏi đội trưởng bước tiếp". The leader reads its text, acceptance and result, so text is not sent with it.
    #[serde(
        rename = "fromWorkItemId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub from_work_item_id: Option<String>,
}
impl CompanySquadRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadRequestMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// One assignment the user approves: the prompt to send and who gets it. Edited rows are sent as the user left them, not as the leader wrote them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadRowInput {
    pub text: String,
    /// Who a work item goes to. herdr names a herdr pane by paneId. session names an omp session on the board by sessionId. new-session opens a fresh omp chat in the item's repo when the item is sent. claude runs the item as one Claude Code run (claude -p) in the item's worktree, or in its repo when read-only; agy runs one Antigravity CLI run (agy, prompt on stdin) in the item's worktree or repo when read-only. auto lets the scheduler pick an idle member in the item's repo, or open one, or start a CLI run, when the item is sent, and the item then takes the concrete assignee.
    pub assignee: WorkItemAssignee,
    /// P0 is the most urgent, P3 the least. A queued item for one agent is sent by priority first, then by creation order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    #[serde(rename = "dependsOn", default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<SquadDependency>>,
    /// Canonical path of the repo or checkout the row works in. Absent means the Company folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// chat is a plain OMP session the user talks to, like an `omp` terminal; the other roles are the Company workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// Name of the omp subagent that does the row, such as scout, task, or reviewer. Absent means the default worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Code areas the row edits, lowercase, such as web:src/app. Read-only agents take none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
}
impl SquadRowInput {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.assignee;
            v.validate()?;
        }
        if let Some(v) = &self.priority {
            crate::limits::check_max_int("SquadRowInput.priority", *v, 3)?;
        }
        if let Some(v) = &self.acceptance {
            crate::limits::check_max_length("SquadRowInput.acceptance", v, 1000)?;
        }
        if let Some(v) = &self.depends_on {
            crate::limits::check_max_items("SquadRowInput.dependsOn", v.len(), 10)?;
            for v in v {
                v.validate()?;
            }
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("SquadRowInput.repo", v, 4096)?;
        }
        if let Some(v) = &self.agent {
            crate::limits::check_max_length("SquadRowInput.agent", v, 64)?;
        }
        if let Some(v) = &self.areas {
            crate::limits::check_max_items("SquadRowInput.areas", v.len(), 8)?;
            for v in v {
                crate::limits::check_max_length("SquadRowInput.areas[]", v, 120)?;
            }
        }
        Ok(())
    }
}

/// Approve a pending proposal with the rows as the user edited them. Creates one work item per row, each carrying the proposal id as squadRunId, and sends them. A resent requestId, or a second approval of an approved proposal, creates nothing new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadApproveMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
    #[serde(rename = "proposalId")]
    pub proposal_id: String,
    pub rows: Vec<SquadRowInput>,
}
impl CompanySquadApproveMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadApproveMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.rows;
            crate::limits::check_max_items("CompanySquadApproveMessage.rows", v.len(), 8)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// Drop a pending proposal. Nothing is created or sent, and the run stops asking the leader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadDismissMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
    #[serde(rename = "proposalId")]
    pub proposal_id: String,
}
impl CompanySquadDismissMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadDismissMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Cancel an unfinished squad run. Approved work items continue independently.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadCancelMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
}
impl CompanySquadCancelMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadCancelMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Remove a finished squad run from the folder's board and persisted squad file. Work items are unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadRemoveMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
}
impl CompanySquadRemoveMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadRemoveMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Run a failed leader turn again with the same context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadRetryMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
}
impl CompanySquadRetryMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadRetryMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadReplyMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
    pub text: String,
}
impl CompanySquadReplyMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadReplyMessage.workspacePath", v, 4096)?;
        }
        {
            let v = &self.text;
            crate::limits::check_max_length("CompanySquadReplyMessage.text", v, 4000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadCloseMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
    #[serde(rename = "runId")]
    pub run_id: String,
}
impl CompanySquadCloseMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length("CompanySquadCloseMessage.workspacePath", v, 4096)?;
        }
        Ok(())
    }
}

/// Check the Claude Code CLI now with claude auth status (cached for a minute). The board answers with a new folder snapshot whose claudeStatus is set. Nothing is sent to any agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanySquadClaudeCheckMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workspacePath")]
    pub workspace_path: String,
}
impl CompanySquadClaudeCheckMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.workspace_path;
            crate::limits::check_max_length(
                "CompanySquadClaudeCheckMessage.workspacePath",
                v,
                4096,
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerViewRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl LedgerViewRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOpenSpecRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl LedgerOpenSpecRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerOpenSpecFileRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub worktree: String,
    #[serde(rename = "changeId")]
    pub change_id: String,
    pub file: LedgerOpenSpecFileName,
}
impl LedgerOpenSpecFileRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTimelineRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "windowMinutes")]
    pub window_minutes: i64,
}
impl LedgerTimelineRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.window_minutes;
            crate::limits::check_int_enum(
                "LedgerTimelineRequestMessage.windowMinutes",
                *v,
                &[15, 60, 360, 1440],
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerFileDiffRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub worktree: String,
    pub path: String,
}
impl LedgerFileDiffRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.worktree;
            crate::limits::check_max_length("LedgerFileDiffRequestMessage.worktree", v, 1024)?;
        }
        {
            let v = &self.path;
            crate::limits::check_max_length("LedgerFileDiffRequestMessage.path", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerFileHistoryRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub path: String,
}
impl LedgerFileHistoryRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("LedgerFileHistoryRequestMessage.path", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCoordinationRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl LedgerCoordinationRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerToolUsageRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub refresh: bool,
}
impl LedgerToolUsageRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSendMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub text: String,
}
impl LedgerSendMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.session_id;
            crate::limits::check_max_length("LedgerSendMessage.sessionId", v, 128)?;
        }
        {
            let v = &self.text;
            crate::limits::check_max_length("LedgerSendMessage.text", v, 4000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl FleetRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Attach a board terminal to one tmux session on one cloud machine (privileged).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTerminalOpenMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
}
impl FleetTerminalOpenMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// The agent to start. Absent means claude. omp needs a machine whose cloud-giao knows `--engine`; an older one refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetTaskCreateMessageEngine {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "omp")]
    Omp,
}

/// Create a worktree on a cloud machine and start Claude (default) or omp in a tmux session (privileged).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTaskCreateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    /// backend, web or app (short names), all = one worktree per repository under one task folder with one agent for the whole feature, or the folder name of any other repository under the machine's /data/home.
    pub repo: String,
    pub slug: String,
    pub prompt: String,
    /// The agent to start. Absent means claude. omp needs a machine whose cloud-giao knows `--engine`; an older one refuses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<FleetTaskCreateMessageEngine>,
}
impl FleetTaskCreateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.prompt;
            crate::limits::check_max_length("FleetTaskCreateMessage.prompt", v, 20000)?;
        }
        Ok(())
    }
}

/// Remove a cloud task the board started - its tmux session, worktrees, local branch and ledger entry - when nothing in it is uncommitted or unpushed (privileged).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTaskCleanMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
    /// Push the unpushed commits of the task's cloud/* branch to origin before removing it, so nothing is lost. Uncommitted files still refuse the clean.
    #[serde(rename = "pushFirst", default, skip_serializing_if = "Option::is_none")]
    pub push_first: Option<bool>,
}
impl FleetTaskCleanMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Start a cloud machine InstaBox has paused or suspended (privileged); answered by a fleetCommandResult.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetMachineWakeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
}
impl FleetMachineWakeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Forward a local port to the machine's Lavish server and return the session URL (privileged).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLavishOpenMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub key: String,
}
impl FleetLavishOpenMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Delete one Lavish page on a cloud machine (ends its session, removes the file; privileged); answered by a fleetCommandResult.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLavishDeleteMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub key: String,
}
impl FleetLavishDeleteMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Restart the Claude Code of one cloud tmux session on the same conversation (stop it, then claude --resume; privileged). Refused while Claude wrote in the last 30 seconds; answered by a fleetCommandResult.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetSessionRestartMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
}
impl FleetSessionRestartMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Read git status and diff of one repository a machine reported (privileged, read-only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetDiffRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub path: String,
}
impl FleetDiffRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("FleetDiffRequestMessage.path", v, 300)?;
        }
        Ok(())
    }
}

/// Read the tmux scrollback of one cloud session once, so the board can scroll it locally (privileged, read-only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetHistoryRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub session: String,
}
impl FleetHistoryRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Queue one fixed remote command for a machine through the hub with the board's command key (privileged); answered by a fleetCommandResult. The hub and the machine refuse main, master, prod and production again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCommandQueueMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub verb: FleetCommandVerb,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}
impl FleetCommandQueueMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.path {
            crate::limits::check_max_length("FleetCommandQueueMessage.path", v, 500)?;
        }
        Ok(())
    }
}

/// Read the hub's recent remote commands with their state and result (privileged, read-only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCommandHistoryRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl FleetCommandHistoryRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

/// Ask which checkouts on the cloud machines are real work for staging, which are junk and which are kept (privileged, read-only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupPlanRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl FleetCleanupPlanRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupSelectedBranch {
    pub machine: String,
    pub path: String,
    pub branch: String,
}
impl FleetCleanupSelectedBranch {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("FleetCleanupSelectedBranch.path", v, 500)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupSelectedJunk {
    pub machine: String,
    pub path: String,
}
impl FleetCleanupSelectedJunk {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("FleetCleanupSelectedJunk.path", v, 500)?;
        }
        Ok(())
    }
}

/// Run the cleanup for the ticked items only (privileged). The server plans again and ignores anything the fresh plan does not list; it never touches main or production. Progress comes as fleetCleanupProgress, the end as fleetCleanupDone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCleanupStartMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub staging: Vec<FleetCleanupSelectedBranch>,
    pub junk: Vec<FleetCleanupSelectedJunk>,
}
impl FleetCleanupStartMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.staging;
            crate::limits::check_max_items("FleetCleanupStartMessage.staging", v.len(), 50)?;
            for v in v {
                v.validate()?;
            }
        }
        {
            let v = &self.junk;
            crate::limits::check_max_items("FleetCleanupStartMessage.junk", v.len(), 100)?;
            for v in v {
                v.validate()?;
            }
        }
        Ok(())
    }
}

/// Send an anchored diff comment to a reported tmux session on the cloud machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetCloudCommentSendMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub machine: String,
    pub path: String,
    pub session: String,
    pub branch: String,
    pub file: String,
    pub line: i64,
    pub snippet: String,
    pub content: String,
}
impl FleetCloudCommentSendMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.path;
            crate::limits::check_max_length("FleetCloudCommentSendMessage.path", v, 300)?;
        }
        {
            let v = &self.branch;
            crate::limits::check_max_length("FleetCloudCommentSendMessage.branch", v, 255)?;
        }
        {
            let v = &self.file;
            crate::limits::check_max_length("FleetCloudCommentSendMessage.file", v, 500)?;
        }
        {
            let v = &self.snippet;
            crate::limits::check_max_length("FleetCloudCommentSendMessage.snippet", v, 1200)?;
        }
        {
            let v = &self.content;
            crate::limits::check_max_length("FleetCloudCommentSendMessage.content", v, 4000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FleetBranchActionMessageAction {
    #[serde(rename = "push")]
    Push,
    #[serde(rename = "create-draft")]
    CreateDraft,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "delete-remote")]
    DeleteRemote,
}

/// Perform a confirmed local work-branch push or pull-request action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetBranchActionMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub action: FleetBranchActionMessageAction,
    pub checkout: String,
    pub branch: String,
}
impl FleetBranchActionMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.checkout;
            crate::limits::check_max_length("FleetBranchActionMessage.checkout", v, 2000)?;
        }
        {
            let v = &self.branch;
            crate::limits::check_max_length("FleetBranchActionMessage.branch", v, 255)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTreeRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl ProjectTreeRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectNodeCreateMessageKind {
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
    #[serde(rename = "group")]
    Group,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNodeCreateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: ProjectNodeCreateMessageKind,
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub name: String,
    /// For a folder, the folder to add. For a project, a folder the new project holds at once; the project is not kept when that folder cannot be added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}
impl ProjectNodeCreateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.parent_id {
            crate::limits::check_max_length("ProjectNodeCreateMessage.parentId", v, 1024)?;
        }
        {
            let v = &self.name;
            crate::limits::check_max_length("ProjectNodeCreateMessage.name", v, 256)?;
        }
        if let Some(v) = &self.path {
            crate::limits::check_max_length("ProjectNodeCreateMessage.path", v, 4096)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNodeUpdateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    pub name: String,
}
impl ProjectNodeUpdateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectNodeUpdateMessage.nodeId", v, 1024)?;
        }
        {
            let v = &self.name;
            crate::limits::check_max_length("ProjectNodeUpdateMessage.name", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNodeDeleteMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId")]
    pub node_id: String,
}
impl ProjectNodeDeleteMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectNodeDeleteMessage.nodeId", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNodeMoveMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<i64>,
}
impl ProjectNodeMoveMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectNodeMoveMessage.nodeId", v, 1024)?;
        }
        if let Some(v) = &self.parent_id {
            crate::limits::check_max_length("ProjectNodeMoveMessage.parentId", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectDiffRequestMessageScope {
    #[serde(rename = "uncommitted")]
    Uncommitted,
    #[serde(rename = "branch")]
    Branch,
    #[serde(rename = "commit")]
    Commit,
    #[serde(rename = "compare")]
    Compare,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDiffRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub checkout: String,
    pub scope: ProjectDiffRequestMessageScope,
    pub sha: String,
}
impl ProjectDiffRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.checkout;
            crate::limits::check_max_length("ProjectDiffRequestMessage.checkout", v, 4096)?;
        }
        {
            let v = &self.sha;
            crate::limits::check_max_length("ProjectDiffRequestMessage.sha", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCommentMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub checkout: String,
    pub file: String,
    pub line: i64,
    pub snippet: String,
    pub content: String,
    #[serde(rename = "receivingSessionId")]
    pub receiving_session_id: String,
}
impl ProjectCommentMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.checkout;
            crate::limits::check_max_length("ProjectCommentMessage.checkout", v, 4096)?;
        }
        {
            let v = &self.file;
            crate::limits::check_max_length("ProjectCommentMessage.file", v, 4096)?;
        }
        {
            let v = &self.snippet;
            crate::limits::check_max_length("ProjectCommentMessage.snippet", v, 12000)?;
        }
        {
            let v = &self.content;
            crate::limits::check_max_length("ProjectCommentMessage.content", v, 4000)?;
        }
        {
            let v = &self.receiving_session_id;
            crate::limits::check_max_length("ProjectCommentMessage.receivingSessionId", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId", default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}
impl ProjectSettingsRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.node_id {
            crate::limits::check_max_length("ProjectSettingsRequestMessage.nodeId", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsSetMessageScope {
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingField {
    #[serde(rename = "engineLeader")]
    EngineLeader,
    #[serde(rename = "engineJudge")]
    EngineJudge,
    #[serde(rename = "engineWorker")]
    EngineWorker,
    #[serde(rename = "claudeModelLeader")]
    ClaudeModelLeader,
    #[serde(rename = "claudeModelJudge")]
    ClaudeModelJudge,
    #[serde(rename = "maxParallel")]
    MaxParallel,
    #[serde(rename = "maxPerRepo")]
    MaxPerRepo,
    #[serde(rename = "minFreeDiskGb")]
    MinFreeDiskGb,
    #[serde(rename = "maxClaudeRuns")]
    MaxClaudeRuns,
    #[serde(rename = "maxAgyRuns")]
    MaxAgyRuns,
    #[serde(rename = "worktreePrepare")]
    WorktreePrepare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectEngine {
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectSettingValue {
    ProjectEngine(ProjectEngine),
    ProjectPrepareScript(ProjectPrepareScript),
    Integer(i64),
    Number(f64),
    Text(String),
}
impl ProjectSettingValue {
    /// Checks the schema limits; an `anyOf` value passes when any matching branch passes.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        match self {
            Self::ProjectPrepareScript(v) => v.validate(),
            Self::Integer(v) => crate::limits::any_of([
                crate::limits::check_max_int("ProjectSettingValue", *v, 24),
                crate::limits::check_max_int("ProjectSettingValue", *v, 8),
                crate::limits::check_max_int("ProjectSettingValue", *v, 500),
            ]),
            Self::Number(v) => crate::limits::check_max_num("ProjectSettingValue", *v, 500.0),
            Self::Text(v) => crate::limits::check_max_length("ProjectSettingValue", v, 256),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsSetMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub scope: ProjectSettingsSetMessageScope,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    pub field: ProjectSettingField,
    pub value: ProjectSettingValue,
}
impl ProjectSettingsSetMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectSettingsSetMessage.nodeId", v, 1024)?;
        }
        {
            let v = &self.value;
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSettingsClearMessageScope {
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "folder")]
    Folder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsClearMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub scope: ProjectSettingsClearMessageScope,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    pub field: ProjectSettingField,
}
impl ProjectSettingsClearMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectSettingsClearMessage.nodeId", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectSessionStartMessageWorktree {
    #[serde(rename = "separate")]
    Separate,
    #[serde(rename = "shared")]
    Shared,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSessionStartMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    pub engine: FleetSessionEngine,
    pub worktree: ProjectSessionStartMessageWorktree,
    #[serde(rename = "taskName")]
    pub task_name: String,
    /// Empty opens the selected interactive CLI without a first prompt; a non-empty prompt is sent to the provider.
    #[serde(rename = "initialPrompt")]
    pub initial_prompt: String,
}
impl ProjectSessionStartMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.node_id;
            crate::limits::check_max_length("ProjectSessionStartMessage.nodeId", v, 1024)?;
        }
        {
            let v = &self.task_name;
            crate::limits::check_max_length("ProjectSessionStartMessage.taskName", v, 256)?;
        }
        {
            let v = &self.initial_prompt;
            crate::limits::check_max_length("ProjectSessionStartMessage.initialPrompt", v, 12000)?;
        }
        Ok(())
    }
}

/// Stops a live ledger session the Project tree lists: its process and the processes it started end. A subagent cannot be stopped alone (it shares its parent's process).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSessionStopMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
}
impl ProjectSessionStopMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.session_id;
            crate::limits::check_max_length("ProjectSessionStopMessage.sessionId", v, 256)?;
        }
        Ok(())
    }
}

/// Reopens a main omp or Claude Code session that exited lately (the ledger still lists it as ended): a new herdr tab in its folder runs the agent resuming its own transcript, and the optional prompt is typed into it. The result names the pane it runs in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSessionWakeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}
impl ProjectSessionWakeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.session_id;
            crate::limits::check_max_length("ProjectSessionWakeMessage.sessionId", v, 256)?;
        }
        if let Some(v) = &self.prompt {
            crate::limits::check_max_length("ProjectSessionWakeMessage.prompt", v, 4000)?;
        }
        Ok(())
    }
}

/// One page of the sessions that stopped (exited, killed, or put to sleep in herdr), newest first, from the whole activity ledger: not only the last day the Project tree carries. `cursor` is a previous page's `nextCursor`; the answer is a projectStoppedPage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectStoppedRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Sessions per page; the server uses 30 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    /// Text looked for, case-insensitive, in the folder path, agent name, session id, transcript file name and herdr pane title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}
impl ProjectStoppedRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.cursor {
            crate::limits::check_max_length("ProjectStoppedRequestMessage.cursor", v, 256)?;
        }
        if let Some(v) = &self.limit {
            crate::limits::check_max_int("ProjectStoppedRequestMessage.limit", *v, 100)?;
        }
        if let Some(v) = &self.query {
            crate::limits::check_max_length("ProjectStoppedRequestMessage.query", v, 200)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectImageSaveMessageMediaType {
    #[serde(rename = "image/png")]
    ImagePng,
    #[serde(rename = "image/jpeg")]
    ImageJpeg,
    #[serde(rename = "image/gif")]
    ImageGif,
    #[serde(rename = "image/webp")]
    ImageWebp,
}

/// Saves an image pasted or dropped into the prompt box under ~/.pixel-agents/attachments, so the text sent to an agent can name its path: a terminal carries text, and agents read an image from its path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectImageSaveMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "mediaType")]
    pub media_type: ProjectImageSaveMessageMediaType,
    #[serde(rename = "dataBase64")]
    pub data_base64: String,
    /// A cloud machine the prompt is going to. The image is also kept there and the saved message carries its path on that machine, since an agent on the machine cannot open a file on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}
impl ProjectImageSaveMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.file_name;
            crate::limits::check_max_length("ProjectImageSaveMessage.fileName", v, 512)?;
        }
        {
            let v = &self.data_base64;
            crate::limits::check_max_length("ProjectImageSaveMessage.dataBase64", v, 13981016)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBranchCompareRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub repo: String,
    #[serde(rename = "branchA")]
    pub branch_a: String,
    #[serde(rename = "branchB")]
    pub branch_b: String,
}
impl ProjectBranchCompareRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.repo;
            crate::limits::check_max_length("ProjectBranchCompareRequestMessage.repo", v, 4096)?;
        }
        {
            let v = &self.branch_a;
            crate::limits::check_max_length("ProjectBranchCompareRequestMessage.branchA", v, 256)?;
        }
        {
            let v = &self.branch_b;
            crate::limits::check_max_length("ProjectBranchCompareRequestMessage.branchB", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMergePreviewRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub repo: String,
    #[serde(rename = "branchA")]
    pub branch_a: String,
    #[serde(rename = "branchB")]
    pub branch_b: String,
}
impl ProjectMergePreviewRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.repo;
            crate::limits::check_max_length("ProjectMergePreviewRequestMessage.repo", v, 4096)?;
        }
        {
            let v = &self.branch_a;
            crate::limits::check_max_length("ProjectMergePreviewRequestMessage.branchA", v, 256)?;
        }
        {
            let v = &self.branch_b;
            crate::limits::check_max_length("ProjectMergePreviewRequestMessage.branchB", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShareCreateMessageKind {
    #[serde(rename = "cloud")]
    Cloud,
    #[serde(rename = "company")]
    Company,
    #[serde(rename = "herdr")]
    Herdr,
}

/// Opens a view-only link to one screen: a cloud terminal (`terminalId`), an omp session the board runs (`sessionId`) or a herdr pane (`paneId`); exactly the one field `kind` names. The answer is a shareResult carrying the new link's token. Refused for a terminal that is not one of those, so a link can never expose a local shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareCreateMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: ShareCreateMessageKind,
    #[serde(
        rename = "terminalId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal_id: Option<i64>,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(rename = "paneId", default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    pub label: String,
    /// Lifetime of the link; the server uses 24 hours when absent.
    #[serde(
        rename = "ttlMinutes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ttl_minutes: Option<i64>,
}
impl ShareCreateMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.session_id {
            crate::limits::check_max_length("ShareCreateMessage.sessionId", v, 200)?;
        }
        if let Some(v) = &self.pane_id {
            crate::limits::check_max_length("ShareCreateMessage.paneId", v, 200)?;
        }
        {
            let v = &self.label;
            crate::limits::check_max_length("ShareCreateMessage.label", v, 200)?;
        }
        if let Some(v) = &self.ttl_minutes {
            crate::limits::check_max_int("ShareCreateMessage.ttlMinutes", *v, 10080)?;
        }
        Ok(())
    }
}

/// Ends one link at once; people watching it are disconnected. The answer is a shareResult.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareRevokeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub token: String,
}
impl ShareRevokeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.token;
            crate::limits::check_max_length("ShareRevokeMessage.token", v, 64)?;
        }
        Ok(())
    }
}

/// Asks for the live links. The answer is a shareResult.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareListRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
}
impl ShareListRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySnapshotRequestSection {
    #[serde(rename = "accounts")]
    Accounts,
    #[serde(rename = "storage")]
    Storage,
    #[serde(rename = "skills")]
    Skills,
    #[serde(rename = "mcp")]
    Mcp,
    #[serde(rename = "claudeRoles")]
    ClaudeRoles,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySnapshotRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub section: LibrarySnapshotRequestSection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}
impl LibrarySnapshotRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkillPreviewRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub id: String,
    #[serde(rename = "sourceId", default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
}
impl LibrarySkillPreviewRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.id;
            crate::limits::check_max_length("LibrarySkillPreviewRequest.id", v, 2048)?;
        }
        if let Some(v) = &self.source_id {
            crate::limits::check_max_length("LibrarySkillPreviewRequest.sourceId", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryClaudeRoleSet {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "::serde_with::rust::double_option"
    )]
    pub effort: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
}
impl LibraryClaudeRoleSet {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySkillModeSetMode {
    #[serde(rename = "name-only")]
    NameOnly,
}

/// Writes skillOverrides in ~/.claude/settings.json for user skills; answered by libraryCommandResult setSkillMode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySkillModeSet {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub names: Vec<String>,
    pub mode: LibrarySkillModeSetMode,
}
impl LibrarySkillModeSet {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.names;
            crate::limits::check_max_items("LibrarySkillModeSet.names", v.len(), 200)?;
            for v in v {
                crate::limits::check_max_length("LibrarySkillModeSet.names[]", v, 128)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryStorageSearchRequestKind {
    #[serde(rename = "workItems")]
    WorkItems,
    #[serde(rename = "sessions")]
    Sessions,
    #[serde(rename = "openViking")]
    OpenViking,
    #[serde(rename = "proofs")]
    Proofs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryStorageSearchRequestAgentType {
    #[serde(rename = "main")]
    Main,
    #[serde(rename = "sub")]
    Sub,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryStorageSearchRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: LibraryStorageSearchRequestKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(rename = "agentType", default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<LibraryStorageSearchRequestAgentType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}
impl LibraryStorageSearchRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.query {
            crate::limits::check_max_length("LibraryStorageSearchRequest.query", v, 200)?;
        }
        if let Some(v) = &self.repo {
            crate::limits::check_max_length("LibraryStorageSearchRequest.repo", v, 1024)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryWorkItemRestore {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "workItemId")]
    pub work_item_id: String,
}
impl LibraryWorkItemRestore {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.work_item_id;
            crate::limits::check_max_length("LibraryWorkItemRestore.workItemId", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryAccountLoginTool {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "omp")]
    Omp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryAccountLogin {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub tool: LibraryAccountLoginTool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}
impl LibraryAccountLogin {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.provider {
            crate::limits::check_max_length("LibraryAccountLogin.provider", v, 128)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryMcpCheckRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub name: String,
}
impl LibraryMcpCheckRequest {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.name;
            crate::limits::check_max_length("LibraryMcpCheckRequest.name", v, 256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrReadMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<i64>,
}
impl HerdrReadMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrReadMessage.paneId", v, 64)?;
        }
        if let Some(v) = &self.lines {
            crate::limits::check_max_int("HerdrReadMessage.lines", *v, 2000)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrPromptMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    pub text: String,
}
impl HerdrPromptMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrPromptMessage.paneId", v, 64)?;
        }
        {
            let v = &self.text;
            crate::limits::check_max_length("HerdrPromptMessage.text", v, 100000)?;
        }
        Ok(())
    }
}

/// The keys the board lets a person press in a herdr agent's UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HerdrKey {
    #[serde(rename = "up")]
    Up,
    #[serde(rename = "down")]
    Down,
    #[serde(rename = "left")]
    Left,
    #[serde(rename = "right")]
    Right,
    #[serde(rename = "enter")]
    Enter,
    #[serde(rename = "esc")]
    Esc,
    #[serde(rename = "tab")]
    Tab,
    #[serde(rename = "shift+tab")]
    ShiftTab,
    #[serde(rename = "ctrl+c")]
    CtrlC,
    #[serde(rename = "1")]
    V1,
    #[serde(rename = "2")]
    V2,
    #[serde(rename = "3")]
    V3,
    #[serde(rename = "y")]
    Y,
    #[serde(rename = "n")]
    N,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrKeysMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    pub keys: Vec<HerdrKey>,
}
impl HerdrKeysMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrKeysMessage.paneId", v, 64)?;
        }
        {
            let v = &self.keys;
            crate::limits::check_max_items("HerdrKeysMessage.keys", v.len(), 16)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrFocusMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
}
impl HerdrFocusMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrFocusMessage.paneId", v, 64)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrRenameMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    /// herdr agent names match [a-z][a-z0-9_-]{0,31}; the server validates.
    pub name: String,
}
impl HerdrRenameMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrRenameMessage.paneId", v, 64)?;
        }
        {
            let v = &self.name;
            crate::limits::check_max_length("HerdrRenameMessage.name", v, 32)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrInfoRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
}
impl HerdrInfoRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrInfoRequestMessage.paneId", v, 64)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrCloseMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
}
impl HerdrCloseMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrCloseMessage.paneId", v, 64)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrWakeMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    /// One line sent with Enter to the sleeping pane, so the session resumes with it. Omit to resume without a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}
impl HerdrWakeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrWakeMessage.paneId", v, 64)?;
        }
        if let Some(v) = &self.prompt {
            crate::limits::check_max_length("HerdrWakeMessage.prompt", v, 4000)?;
        }
        Ok(())
    }
}

/// Opens or renews a live screen watch on a pane. Sending watching as false closes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdrWatchMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "paneId")]
    pub pane_id: String,
    pub watching: bool,
}
impl HerdrWatchMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.pane_id;
            crate::limits::check_max_length("HerdrWatchMessage.paneId", v, 64)?;
        }
        Ok(())
    }
}

/// "Dọn ngay": stop every managed omp headless browser that has zero pages
/// now, without waiting out the grace period. A browser with pages is never
/// touched. Privileged; answered by a `browserReaperStatus` broadcast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserReaperReapNow {}
impl BrowserReaperReapNow {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageLimitsRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Read OMP again instead of answering from the server's cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}
impl UsageLimitsRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageHistoryRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub days: i64,
    /// Read OMP again instead of answering from the server's cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}
impl UsageHistoryRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.days;
            crate::limits::check_int_enum("UsageHistoryRequestMessage.days", *v, &[1, 7, 30])?;
        }
        Ok(())
    }
}

/// Window read from ~/.omp/stats.db; 7d and 30d start at local midnight that many days back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageStatsRequestMessageRange {
    #[serde(rename = "7d")]
    V7d,
    #[serde(rename = "30d")]
    V30d,
    #[serde(rename = "all")]
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageStatsRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Window read from ~/.omp/stats.db; 7d and 30d start at local midnight that many days back.
    pub range: UsageStatsRequestMessageRange,
    /// Read OMP again instead of answering from the server's cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}
impl UsageStatsRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageClaudeRequestMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Window of Claude Code transcript usage, starting at local midnight that many days back.
    pub days: i64,
    /// Scan the transcripts again instead of answering from the server's cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}
impl UsageClaudeRequestMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.days;
            crate::limits::check_int_enum("UsageClaudeRequestMessage.days", *v, &[7, 30])?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalAttachMessage {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<i64>,
}
impl TerminalAttachMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        if let Some(v) = &self.cols {
            crate::limits::check_max_int("TerminalAttachMessage.cols", *v, 500)?;
        }
        if let Some(v) = &self.rows {
            crate::limits::check_max_int("TerminalAttachMessage.rows", *v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalInputMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "leaseId")]
    pub lease_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    /// One input chunk; never queued across a disconnect.
    pub data: String,
}
impl TerminalInputMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.data;
            crate::limits::check_max_length("TerminalInputMessage.data", v, 8192)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalResizeMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(rename = "leaseId")]
    pub lease_id: String,
    pub cols: i64,
    pub rows: i64,
}
impl TerminalResizeMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        {
            let v = &self.cols;
            crate::limits::check_max_int("TerminalResizeMessage.cols", *v, 500)?;
        }
        {
            let v = &self.rows;
            crate::limits::check_max_int("TerminalResizeMessage.rows", *v, 300)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalDetachMessage {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "runEpoch")]
    pub run_epoch: i64,
    #[serde(rename = "leaseId")]
    pub lease_id: String,
}
impl TerminalDetachMessage {
    /// Checks the schema limits (maxLength, maxItems, maximum) of this value.
    pub fn validate(&self) -> Result<(), crate::LimitError> {
        Ok(())
    }
}
