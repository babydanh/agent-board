//! `verificationDiscovery.ts`: the verification profiles a workspace offers, read from its
//! `package.json` scripts and lockfiles. Nothing is installed or written; each script becomes one
//! shell-free argv (a package's JavaScript entry under node, never a `.cmd` shim) or is skipped
//! with the reason.
//!
//! Node's own executable runs the JavaScript entries there; this host has none, so the entries
//! run under `NODE` when set (and present, for an entry), else `node` from `PATH`. A script
//! that names itself through its package manager is skipped (Node recurses until its stack
//! overflows).
//!
//! Scope: per call, no state.

use std::path::{Component, Path, PathBuf};

use pa_domain::company::verification::{
    COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS, COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS,
};
use serde_json::{Map, Value, json};

/// Lockfiles and the package manager each names, in Node's order.
const LOCKFILES: [(&str, &str); 6] = [
    ("package-lock.json", "npm"),
    ("npm-shrinkwrap.json", "npm"),
    ("yarn.lock", "yarn"),
    ("pnpm-lock.yaml", "pnpm"),
    ("bun.lockb", "bun"),
    ("bun.lock", "bun"),
];

/// Script names worth offering, by the profile they produce.
const SCRIPT_ROLES: [(&str, &[&str]); 4] = [
    ("test", &["test", "tests", "check:tests"]),
    (
        "typecheck",
        &["typecheck", "type-check", "check:types", "types"],
    ),
    ("lint", &["lint", "check:lint"]),
    ("build", &["build", "compile"]),
];

/// Package managers whose run form names another script.
const RUN_FORMS: [&str; 4] = ["npm", "pnpm", "yarn", "bun"];

/// How deep `npm run` may name scripts that name scripts.
const MAX_RUN_DEPTH: usize = 16;

/// What a workspace can verify with.
#[derive(Debug, Default)]
pub struct Discovery {
    /// `VerificationProfile` values, in role order.
    pub profiles: Vec<Value>,
    /// The package manager the lockfiles name, or `unknown`.
    pub package_manager: String,
    /// The lockfiles present.
    pub lockfiles: Vec<String>,
    /// Scripts seen but not turned into one safe argv, with the reason.
    pub skipped: Vec<(String, String)>,
}

/// A command, or why there is none.
type Resolved = Result<(String, Vec<String>), String>;

fn read_json(file: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(file).ok()?;
    match serde_json::from_str(&text).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// `path.resolve(base, relative)` without touching the disk.
fn resolve(base: &Path, relative: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for component in base.join(relative).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn env_runtime(name: &str, fallback: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// `javaScriptRuntime`: what runs a JavaScript entry.
fn javascript_runtime() -> String {
    std::env::var("NODE")
        .ok()
        .filter(|v| !v.is_empty() && Path::new(v).exists())
        .unwrap_or_else(|| "node".to_owned())
}

/// `resolvePackageEntry`: the JavaScript entry a package publishes for its own name.
fn package_entry(root: &Path, name: &str) -> Option<PathBuf> {
    let package_root = root.join("node_modules").join(name);
    let manifest = read_json(&package_root.join("package.json"))?;
    let bin = manifest.get("bin")?;
    let named = match bin {
        Value::String(path) if !name.starts_with('@') => path.as_str(),
        Value::Object(map) => map.get(name)?.as_str()?,
        _ => return None,
    };
    Some(resolve(&package_root, named))
}

fn package_of(program: &str) -> &str {
    let segments: Vec<&str> = program.split('/').collect();
    if program.starts_with('@') && segments.len() == 2 {
        return program;
    }
    segments.first().copied().unwrap_or(program)
}

fn not_installed(program: &str) -> String {
    format!("{} is not installed in this workspace", package_of(program))
}

/// `toResolvedCommand`.
fn to_command(entry: &Path, rest: &[String]) -> Resolved {
    let shown = entry.to_string_lossy().into_owned();
    let extension = entry
        .extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase());
    if matches!(extension.as_str(), "cmd" | "bat" | "ps1") {
        return Err(format!(
            "{shown} is a shell wrapper; run the JavaScript entry point directly"
        ));
    }
    if !entry.exists() {
        return Err(format!("{shown} does not exist"));
    }
    if matches!(extension.as_str(), "js" | "mjs" | "cjs") {
        let mut argv = vec![shown];
        argv.extend_from_slice(rest);
        return Ok((javascript_runtime(), argv));
    }
    Ok((shown, rest.to_vec()))
}

fn strip_suffix_ci<'a>(word: &'a str, suffixes: &[&str]) -> &'a str {
    for suffix in suffixes {
        let cut = word.len().saturating_sub(suffix.len());
        if word.is_char_boundary(cut) && word[cut..].eq_ignore_ascii_case(suffix) {
            return &word[..cut];
        }
    }
    word
}

fn is_shell_chain(script: &str) -> bool {
    script.contains(['|', ';', '&', '<', '>', '`', '\n', '\r'])
        || script.contains("$(")
        || script.contains("${")
}

/// `resolveScriptCommand`.
fn resolve_script(
    root: &Path,
    script: &str,
    scripts: &Map<String, Value>,
    depth: usize,
) -> Resolved {
    if is_shell_chain(script) {
        return Err(
            "the script chains commands or redirects output, which one argv cannot express"
                .to_owned(),
        );
    }
    let mut words = script.split_whitespace();
    let Some(program) = words.next() else {
        return Err("the script is empty".to_owned());
    };
    let rest: Vec<String> = words
        .filter(|w| !w.starts_with('-'))
        .map(str::to_owned)
        .collect();
    let manager = strip_suffix_ci(program, &[".cmd", ".bat", ".exe"]);
    if RUN_FORMS.contains(&manager) {
        let verb = rest.first().map_or("", String::as_str);
        let target = if verb == "run" || verb == "run_script" {
            rest.get(1).map(String::as_str)
        } else {
            Some(verb)
        };
        let named = target.and_then(|t| scripts.get(t)).and_then(Value::as_str);
        let Some(named) = named.filter(|_| depth < MAX_RUN_DEPTH) else {
            return Err(format!(
                "{manager} would run a script this manifest does not define"
            ));
        };
        return resolve_script(root, named, scripts, depth + 1);
    }
    match strip_suffix_ci(program, &[".exe"]) {
        "node" => return Ok((env_runtime("NODE", "node"), rest)),
        "bun" => return Ok((env_runtime("BUN", "bun"), rest)),
        _ => {}
    }
    if program == "npx" || program == "pnpx" {
        let Some(target) = rest.first() else {
            return Err("npx was given no package".to_owned());
        };
        let entry = package_entry(root, package_of(target)).ok_or_else(|| not_installed(target))?;
        return to_command(&entry, &rest[1..]);
    }
    if program.starts_with('.') || Path::new(program).is_absolute() {
        return to_command(&resolve(root, program), &rest);
    }
    let entry = package_entry(root, package_of(program)).ok_or_else(|| not_installed(program))?;
    to_command(&entry, &rest)
}

/// `readManifest`: the non-blank string scripts and the manifest's name.
fn read_manifest(root: &Path) -> Option<(Map<String, Value>, String)> {
    let manifest = read_json(&root.join("package.json"))?;
    let scripts: Map<String, Value> = manifest
        .get("scripts")?
        .as_object()?
        .iter()
        .filter(|(_, v)| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let name = manifest
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("workspace")
        .to_owned();
    Some((scripts, name))
}

/// `discoverVerificationProfiles`.
#[must_use]
pub fn discover(root: &Path) -> Discovery {
    let mut found = Discovery {
        package_manager: "unknown".to_owned(),
        ..Discovery::default()
    };
    for (name, manager) in LOCKFILES {
        if !root.join(name).exists() {
            continue;
        }
        found.lockfiles.push(name.to_owned());
        // npm's lockfile wins ties: it is the only one that also pins the tree.
        if found.package_manager == "unknown" || manager == "npm" {
            manager.clone_into(&mut found.package_manager);
        }
    }
    let Some((scripts, manifest_name)) = read_manifest(root) else {
        return found;
    };
    let mut prerequisites = vec![format!("package.json:{manifest_name}")];
    prerequisites.extend(found.lockfiles.iter().cloned());
    for (profile_id, candidates) in SCRIPT_ROLES {
        let Some(script_name) = candidates.iter().find(|c| scripts.contains_key(**c)) else {
            continue;
        };
        let script = scripts[*script_name].as_str().unwrap_or_default();
        let (file, argv) = match resolve_script(root, script, &scripts, 0) {
            Ok(command) => command,
            Err(reason) => {
                found.skipped.push(((*script_name).to_owned(), reason));
                continue;
            }
        };
        found.profiles.push(json!({
            "id": profile_id,
            "criterionIds": [],
            "commands": [ {
                "id": format!("{profile_id}:{script_name}"),
                "executable": file,
                "argv": argv,
                // `.` is the Contract validator's marker for the workspace root.
                "cwd": ".",
                "timeoutSeconds": COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS
                    .min(COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS),
            } ],
            "prerequisites": prerequisites,
            "outputScopes": [],
        }));
    }
    found
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use super::discover;

    fn workspace(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pa-vdisc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("node_modules/vitest")).expect("dirs");
        root
    }

    fn put(root: &Path, file: &str, text: &str) {
        std::fs::write(root.join(file), text).expect("write");
    }

    // TC-VDISC-01 (verificationDiscovery.ts:290): each role takes its first script; a script is
    // followed through `npm run` to an installed package's JavaScript entry under node, a
    // chain or a missing package is skipped with its reason.
    #[test]
    fn scripts_resolve_to_one_shell_free_argv_or_are_skipped() {
        let root = workspace("scripts");
        put(
            &root,
            "package.json",
            &json!({ "name": "demo", "scripts": {
                "test": "npm run unit", "unit": "vitest run --reporter dot",
                "lint": "eslint . && prettier --check .",
                "typecheck": "tsc --noEmit",
                "build": "node build.mjs", "compile": "ignored"
            } })
            .to_string(),
        );
        put(&root, "package-lock.json", "{}");
        put(
            &root,
            "node_modules/vitest/package.json",
            r#"{"bin":{"vitest":"vitest.mjs"}}"#,
        );
        put(&root, "node_modules/vitest/vitest.mjs", "");
        let found = discover(&root);
        assert_eq!(found.package_manager, "npm");
        assert_eq!(found.lockfiles, ["package-lock.json"]);
        let ids: Vec<&str> = found
            .profiles
            .iter()
            .map(|p| p["id"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(ids, ["test", "build"]);
        let test = &found.profiles[0];
        assert_eq!(test["criterionIds"], json!([]));
        assert_eq!(test["outputScopes"], json!([]));
        assert_eq!(
            test["prerequisites"],
            json!(["package.json:demo", "package-lock.json"])
        );
        let command = &test["commands"][0];
        assert_eq!(command["id"], "test:test");
        assert_eq!(command["cwd"], ".");
        assert_eq!(command["timeoutSeconds"], 600);
        let entry = root.join("node_modules").join("vitest").join("vitest.mjs");
        assert_eq!(
            command["argv"],
            json!([entry.to_string_lossy(), "run", "dot"])
        );
        assert_eq!(
            found.profiles[1]["commands"][0]["argv"],
            json!(["build.mjs"])
        );
        assert_eq!(found.profiles[1]["commands"][0]["id"], "build:build");
        let skipped: Vec<(String, String)> = found.skipped.clone();
        assert_eq!(skipped.len(), 2, "{skipped:?}");
        assert_eq!(skipped[0].0, "typecheck");
        assert_eq!(skipped[0].1, "tsc is not installed in this workspace");
        assert_eq!(skipped[1].0, "lint");
        assert_eq!(
            skipped[1].1,
            "the script chains commands or redirects output, which one argv cannot express"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // TC-VDISC-02: no manifest (or no scripts) is no profile; the lockfile is still reported.
    #[test]
    fn a_folder_without_scripts_has_no_profile() {
        let root = workspace("empty");
        put(&root, "yarn.lock", "");
        let found = discover(&root);
        assert_eq!(found.profiles, Vec::<Value>::new());
        assert_eq!(found.package_manager, "yarn");
        put(&root, "package.json", r#"{"name":"x"}"#);
        assert_eq!(discover(&root).profiles, Vec::<Value>::new());
        let _ = std::fs::remove_dir_all(&root);
    }
}
