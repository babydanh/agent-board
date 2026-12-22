//! Ported board services exposed to the Node server over `pa-rpc`.
//!
//! Each service has a name that is both its RPC prefix (`<name>.<method>`)
//! and its token in `PIXEL_AGENTS_RUST_SERVICES`; the host registers only the
//! listed ones, and Node swaps in a stub for exactly those
//! (`server/src/rust/services.ts`).

#[cfg(test)]
#[path = "../../pa-rpc/src/alloc_probe.rs"]
mod alloc_probe;
pub mod fleet;
pub mod folder_picker;
pub mod herdr;
pub mod ledger;
pub mod library;
pub mod omp_bridge;
pub mod projects;
pub mod reaper;
pub mod runners;
pub mod slices;
pub mod squad;
pub mod supervisor;
pub mod terminal;
pub mod usage;
pub mod voice;
pub mod work_items;

use std::path::PathBuf;
use std::sync::Arc;

use slices::{SliceHandles, SliceHooks};

/// Comma-separated names of the services Rust serves (default: none).
pub const RUST_SERVICES_ENV: &str = "PIXEL_AGENTS_RUST_SERVICES";

/// Whether `name` is in a `PIXEL_AGENTS_RUST_SERVICES` list. Items are
/// trimmed and compared case-insensitively, as `parseRustServices` does.
#[must_use]
pub fn is_listed(list: &str, name: &str) -> bool {
    list.split(',')
        .any(|item| item.trim().eq_ignore_ascii_case(name))
}

/// Replaces the `reg.exe` the voice service runs. The contract fakes set it, and
/// the production host reads it too (it runs the same `register`), so only an
/// absolute path is taken: a relative one would resolve against the working
/// directory or PATH, which is what the system path guards against.
pub const REG_EXE_ENV: &str = "PIXEL_AGENTS_REG_EXE";

/// Replaces the `powershell.exe` the reaper's memory read runs on Windows, under
/// the same rule as [`REG_EXE_ENV`]: the contract fakes set it, and only an
/// absolute path is taken.
pub const POWERSHELL_EXE_ENV: &str = "PIXEL_AGENTS_POWERSHELL_EXE";

/// Where the services reach outside services; production uses the defaults.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Groq's transcription endpoint (a fake on loopback in tests).
    pub groq_url: String,
    /// The `reg.exe` the Groq key is read with on Windows: the system one by
    /// default, so a same-named program earlier on PATH cannot answer.
    pub reg: PathBuf,
    /// The `powershell.exe` the reaper reads process memory with on Windows:
    /// the system one by default, for the same reason.
    pub powershell: PathBuf,
    /// Where the herdr link reaches herdr, git and the omp files.
    pub herdr: herdr::HerdrSettings,
    /// Where the ledger reads activity.db and which git and python it runs.
    pub ledger: ledger::LedgerSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self::from_lookup(|_| None)
    }
}

impl Settings {
    /// The defaults with the program overrides found in the environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// The defaults with the program overrides `lookup` returns; an override
    /// that is not an absolute path is ignored. The Groq URL is never read from
    /// it: that endpoint receives the key.
    #[must_use]
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let program = |env: &str, name: &str| {
            lookup(env)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| pa_os::system::system_program(name))
        };
        Self {
            groq_url: voice::GROQ_TRANSCRIBE_URL.to_owned(),
            reg: program(REG_EXE_ENV, "reg.exe"),
            powershell: program(POWERSHELL_EXE_ENV, r"WindowsPowerShell\v1.0\powershell.exe"),
            herdr: herdr::HerdrSettings::default(),
            ledger: ledger::LedgerSettings::default(),
        }
    }
}

/// Adds every ported service named in `list` to `registry`. Names this crate
/// does not serve are ignored: Node keeps its own implementation for them.
#[must_use]
pub fn register(registry: pa_rpc::Registry, list: &str) -> pa_rpc::Registry {
    register_with(registry, list, &Settings::from_env())
}

/// [`register`] with explicit [`Settings`].
#[must_use]
pub fn register_with(
    registry: pa_rpc::Registry,
    list: &str,
    settings: &Settings,
) -> pa_rpc::Registry {
    register_slices_with(registry, list, settings).0
}

/// [`register`], plus the hooks the host runs when a Node generation ends.
#[must_use]
pub fn register_slices(registry: pa_rpc::Registry, list: &str) -> (pa_rpc::Registry, SliceHooks) {
    register_slices_with(registry, list, &Settings::from_env())
}

/// A slice module's registration function.
type RegisterSlice = fn(pa_rpc::Registry, &mut SliceHandles) -> pa_rpc::Registry;

/// The P3 slices in dependency order, so a slice finds the handles of the
/// slices it requires (design §12b.3).
const SLICES: [(&str, RegisterSlice); 9] = [
    (supervisor::NAME, supervisor::register),
    (omp_bridge::NAME, omp_bridge::register),
    (runners::NAME, runners::register),
    (library::NAME, library::register),
    (terminal::NAME, terminal::register),
    (fleet::NAME, fleet::register),
    (projects::NAME, projects::register),
    (work_items::NAME, work_items::register),
    (squad::NAME, squad::register),
];

/// [`register_slices`] with explicit [`Settings`]: the P2 services, the
/// shared `slices` service and every listed P3 slice.
#[must_use]
pub fn register_slices_with(
    registry: pa_rpc::Registry,
    list: &str,
    settings: &Settings,
) -> (pa_rpc::Registry, SliceHooks) {
    let mut handles = SliceHandles::default();
    let mut registry = slices::register(register_services(registry, list, settings, &mut handles));
    for (name, register) in SLICES {
        if is_listed(list, name) {
            handles.registering(name);
            registry = register(registry, &mut handles);
        }
    }
    (registry, handles.into_hooks())
}

/// The P2 services named in `list`.
fn register_services(
    mut registry: pa_rpc::Registry,
    list: &str,
    settings: &Settings,
    handles: &mut SliceHandles,
) -> pa_rpc::Registry {
    // Taken before `with` consumes the registry: the usage reads call back into Node through it.
    let hub = registry.hub();
    if is_listed(list, folder_picker::NAME) {
        registry = registry.with(
            folder_picker::NAME,
            Arc::new(folder_picker::FolderPicker::new()),
        );
    }
    if is_listed(list, herdr::NAME) {
        let herdr = Arc::new(herdr::Herdr::new(hub.clone(), &settings.herdr));
        // Published for the slices that require herdr (work items read its roster, projects starts agents through it, §12b.3).
        handles.insert(herdr::NAME, Arc::clone(&herdr));
        registry = registry.with(herdr::NAME, herdr);
    }
    if is_listed(list, ledger::NAME) {
        let ledger = Arc::new(ledger::Ledger::new(hub.clone(), &settings.ledger));
        // Published for the slices that require the ledger (work items' conflict check, §12b.3).
        handles.insert(ledger::NAME, Arc::clone(&ledger));
        registry = registry.with(ledger::NAME, ledger);
    }
    if is_listed(list, usage::NAME) {
        registry = registry.with(usage::NAME, Arc::new(usage::Usage::new(hub.clone())));
    }
    if is_listed(list, voice::NAME) {
        registry = registry.with(voice::NAME, Arc::new(voice::Voice::with_settings(settings)));
    }
    if is_listed(list, reaper::NAME) {
        registry = registry.with(
            reaper::NAME,
            Arc::new(reaper::Reaper::new(hub, settings.powershell.clone())),
        );
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::{POWERSHELL_EXE_ENV, REG_EXE_ENV, Settings, is_listed};

    #[test]
    fn settings_should_take_reg_from_its_override() {
        let fake = std::env::temp_dir().join("fakes").join("reg.exe");
        let settings = Settings::from_lookup(|name| {
            (name == REG_EXE_ENV).then(|| fake.to_string_lossy().into_owned())
        });
        assert_eq!(settings.reg, fake);
    }

    #[test]
    fn settings_should_take_powershell_from_its_override() {
        let fake = std::env::temp_dir().join("fakes").join("powershell.exe");
        let settings = Settings::from_lookup(|name| {
            (name == POWERSHELL_EXE_ENV).then(|| fake.to_string_lossy().into_owned())
        });
        assert_eq!(settings.powershell, fake);
    }

    #[cfg(windows)]
    #[test]
    fn settings_should_run_the_system_powershell_by_default() {
        assert_eq!(
            Settings::from_lookup(|_| None).powershell,
            pa_os::system::system_program(r"WindowsPowerShell\v1.0\powershell.exe")
        );
    }

    #[test]
    fn settings_should_ignore_a_relative_reg_override() {
        let settings =
            Settings::from_lookup(|name| (name == REG_EXE_ENV).then(|| "fakes/reg.exe".to_owned()));
        assert_eq!(settings.reg, pa_os::system::system_program("reg.exe"));
    }

    #[cfg(windows)]
    #[test]
    fn settings_should_run_the_system_reg_by_default() {
        assert_eq!(
            Settings::from_lookup(|_| None).reg,
            pa_os::system::system_program("reg.exe")
        );
    }

    #[test]
    fn settings_from_the_environment_should_never_move_the_groq_url() {
        let settings = Settings::from_lookup(|_| Some("http://127.0.0.1:1/x".to_owned()));
        assert_eq!(settings.groq_url, crate::voice::GROQ_TRANSCRIBE_URL);
    }

    #[test]
    fn is_listed_should_match_case_insensitively() {
        assert!(is_listed("voice, FolderPicker", "folderPicker"));
    }

    #[test]
    fn is_listed_should_ignore_a_partial_name() {
        assert!(!is_listed("folderPickerX,folder", "folderPicker"));
    }

    #[test]
    fn is_listed_should_be_false_for_an_empty_list() {
        assert!(!is_listed("", "folderPicker"));
    }
}
