//! The Claude account of this computer. It is kept encrypted for this Windows user, one file per
//! account, and only a wrapper puts it into the environment. Opened from an icon the app has none,
//! so it reads the chosen one and starts itself again with it. The token is never written or shown.

use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";
/// Set on the second start: one try, whatever comes of it.
const TRIED: &str = "ORCHESTRA_ACCOUNT_TRIED";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The path comes through the environment, so no quote in it can end the text.
const READ: &str = "[Net.NetworkCredential]::new('', (Import-Clixml -LiteralPath $env:ORCHESTRA_ACCOUNT)).Password";

/// Whether this process was replaced by one that has the token, and must end.
pub fn started_again() -> bool {
    if std::env::var_os(TOKEN).is_some() || std::env::var_os(TRIED).is_some() {
        return false;
    }
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let Some(token) = home
        .and_then(|home| chosen(&home))
        .and_then(|file| read(&file))
    else {
        return false;
    };
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let mut again = Command::new(program);
    again.args(std::env::args_os().skip(1));
    again.env(TOKEN, token).env(TRIED, "1").spawn().is_ok()
}

/// The file of the account in use: the first one unless another is chosen.
fn chosen(home: &Path) -> Option<PathBuf> {
    let name = std::fs::read_to_string(home.join(".claude-active-acc"));
    let name = name.map_or_else(|_| "1".to_owned(), |text| text.trim().to_owned());
    let known = !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit());
    let file = home.join(format!(".claude-acc{name}.xml"));
    (known && file.is_file()).then_some(file)
}

fn read(file: &Path) -> Option<String> {
    let mut reader = Command::new("powershell");
    reader.args(["-NoProfile", "-NonInteractive", "-Command", READ]);
    reader.env("ORCHESTRA_ACCOUNT", file);
    let out = reader.creation_flags(CREATE_NO_WINDOW).output().ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !token.is_empty()).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_account_is_taken_and_nothing_else() {
        let home = std::env::temp_dir().join(format!("orchestra-account-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let put = |name: &str, text: &str| std::fs::write(home.join(name), text).unwrap();
        assert_eq!(chosen(&home), None, "no file at all");
        put(".claude-acc1.xml", "");
        assert_eq!(chosen(&home), Some(home.join(".claude-acc1.xml")));
        put(".claude-acc2.xml", "");
        put(".claude-active-acc", "2\r\n");
        assert_eq!(chosen(&home), Some(home.join(".claude-acc2.xml")));
        put(".claude-active-acc", "../2");
        assert_eq!(chosen(&home), None, "a name is a number");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
