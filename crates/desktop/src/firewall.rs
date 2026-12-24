//! Windows Defender Firewall. Windows asks once whether an app may receive connections;
//! "Cancel", or an account that may not decide, leaves a rule that blocks it, and nearby
//! transfers then fail with nothing on screen. The app reads which rules it has and can
//! ask an administrator to replace them.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Allowed,
    /// By a rule about this app. It wins over any that allow it.
    Blocked,
    /// No rule: Windows asks on the first nearby receive.
    Unset,
}

impl Access {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Blocked => "blocked",
            Self::Unset => "unset",
        }
    }
}

/// What `rules`, in the form the registry keeps them (`v2.33|Action=Allow|Dir=In|…`),
/// say about connections to `program`.
#[cfg_attr(not(windows), allow(dead_code))]
fn access(rules: impl IntoIterator<Item = String>, program: &str) -> Access {
    let mut found = Access::Unset;
    for rule in rules {
        let is = |name: &str, value: &str| {
            rule.split('|').any(|part| {
                part.split_once('=')
                    .is_some_and(|(n, v)| n == name && v.to_lowercase() == value.to_lowercase())
            })
        };
        if !(is("App", program) && is("Dir", "In") && is("Active", "TRUE")) {
            continue;
        }
        if is("Action", "Block") {
            return Access::Blocked;
        }
        if is("Action", "Allow") {
            found = Access::Allowed;
        }
    }
    found
}

/// `None` where there is no such firewall, or its rules cannot be read.
#[cfg(not(windows))]
pub fn state() -> Option<Access> {
    None
}

#[cfg(windows)]
pub use windows::{allow, ask_to_allow, state};

#[cfg(windows)]
mod windows {
    use std::io::{Error, Result};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    use super::{Access, access};

    const RULES: &str =
        r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn state() -> Option<Access> {
        let program = std::env::current_exe().ok()?;
        let rules = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(RULES).ok()?;
        let texts = rules
            .enum_values()
            .filter_map(|value| Some(value.ok()?.1.to_string()));
        Some(access(texts, program.to_str()?))
    }

    /// A program of Windows itself, by its full path: these run as administrator, so
    /// one of the same name elsewhere must not be found first.
    fn system(program: &str) -> PathBuf {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&windows).join("System32").join(program)
    }

    fn netsh(arguments: &[&str]) -> Result<bool> {
        let mut command = Command::new(system("netsh.exe"));
        command.args(["advfirewall", "firewall"]).args(arguments);
        let done = command.creation_flags(CREATE_NO_WINDOW).output()?;
        Ok(done.status.success())
    }

    /// Replace the rules about this program by one that lets devices of the same
    /// network reach it. Needs an administrator.
    pub fn allow() -> Result<()> {
        let program = std::env::current_exe()?;
        let program = format!("program={}", program.display());
        // Fails if there are none.
        netsh(&["delete", "rule", "name=all", "dir=in", &program])?;
        let added = netsh(&[
            "add",
            "rule",
            "name=Sharely",
            "dir=in",
            "action=allow",
            // Windows takes most home networks for public ones.
            "profile=any",
            "remoteip=localsubnet",
            &program,
        ])?;
        if added {
            return Ok(());
        }
        Err(Error::other("Windows did not accept the firewall rule."))
    }

    /// Start this program again as administrator, with `argument` telling it to call
    /// `allow`. Windows asks the user first. Returns the rules that resulted.
    pub fn ask_to_allow(argument: &str) -> Result<Option<Access>> {
        let powershell = system(r"WindowsPowerShell\v1.0\powershell.exe");
        // Passed as variables, so nothing in the path is taken for a command.
        let start = "Start-Process -FilePath $env:SHARELY_PROGRAM \
             -ArgumentList $env:SHARELY_ARGUMENT -Verb RunAs -Wait";
        Command::new(powershell)
            .args(["-NoProfile", "-NonInteractive", "-Command", start])
            .env("SHARELY_PROGRAM", std::env::current_exe()?)
            .env("SHARELY_ARGUMENT", argument)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        Ok(state())
    }

    /// Changes this computer's firewall, so only CI runs it (desktop.yml).
    #[test]
    #[ignore = "needs an administrator and changes the firewall"]
    fn a_block_is_replaced() {
        let program = format!("program={}", std::env::current_exe().unwrap().display());
        let block = ["add", "rule", "name=x", "dir=in", "action=block", &program];
        assert_eq!(state(), Some(Access::Unset));
        assert!(netsh(&block).unwrap());
        assert_eq!(state(), Some(Access::Blocked));
        allow().unwrap();
        assert_eq!(state(), Some(Access::Allowed));
        assert!(netsh(&["delete", "rule", "name=all", &program]).unwrap());
        assert_eq!(state(), Some(Access::Unset));
    }
}

#[cfg(test)]
mod tests {
    use super::{Access, access};

    const PROGRAM: &str = r"C:\Users\Ana\AppData\Local\Sharely\Sharely.exe";

    fn rule(action: &str, active: &str, direction: &str, program: &str) -> String {
        format!(
            "v2.33|Action={action}|Active={active}|Dir={direction}|Protocol=17|Profile=Public|\
             App={program}|Name=Sharely|"
        )
    }

    #[test]
    fn a_block_wins_and_other_rules_do_not_count() {
        let allow = rule("Allow", "TRUE", "In", &PROGRAM.to_uppercase());
        let block = rule("Block", "TRUE", "In", PROGRAM);
        let unrelated = [
            rule("Block", "FALSE", "In", PROGRAM),
            rule("Block", "TRUE", "Out", PROGRAM),
            rule("Block", "TRUE", "In", r"C:\Other\Sharely.exe"),
            "nonsense".to_owned(),
        ];
        let state = |more: &[&String]| {
            let rules = unrelated.iter().chain(more.iter().copied()).cloned();
            access(rules, PROGRAM)
        };
        assert_eq!(state(&[]), Access::Unset);
        assert_eq!(state(&[&allow]), Access::Allowed);
        assert_eq!(state(&[&block, &allow]), Access::Blocked);
        assert_eq!(state(&[&allow, &block]), Access::Blocked);
    }
}
