//! Where the programs of the servers an author adds are looked for.
//!
//! An App opened from Finder or the Dock has the system's few directories
//! for a PATH, not the one the author's shell has, so `npx`, `uvx` and the
//! `node` behind them are not found (MCP-028). The PATH of the author's
//! login shell is read once, kept in memory and given to these servers
//! alone. Nothing else of that shell is read, and neither the App's own
//! environment nor a log gets it. A program started from the Start menu
//! has the whole PATH already.
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// What a server's command could not be found as; the settings name it.
pub const NOT_FOUND: &str = "MCP command not found: ";

/// Whether `command` is a program's name alone, looked up on the PATH.
pub(super) fn is_name(command: &str) -> bool {
    !command.is_empty() && Path::new(command).file_name() == Some(OsStr::new(command))
}

/// The program `command` names and the PATH its process gets: the author's
/// own for this server, else the login shell's.
pub(super) async fn locate(
    command: &str,
    env: &BTreeMap<String, String>,
) -> crate::Result<(PathBuf, Option<OsString>)> {
    let missing = || format!("{NOT_FOUND}{command}");
    if !is_name(command) && !Path::new(command).is_file() {
        return Err(missing());
    }
    if let Some(own) = env.get("PATH") {
        return Ok((
            find(command, own.as_ref()).ok_or_else(missing)?,
            Some(own.into()),
        ));
    }
    let searched = search_path(false).await;
    if let Some(found) = find(command, searched.as_deref().unwrap_or_default()) {
        return Ok((found, searched));
    }
    // Installed since the shell was read: its PATH may have a new place.
    let searched = search_path(true).await;
    let found = find(command, searched.as_deref().unwrap_or_default());
    Ok((found.ok_or_else(missing)?, searched))
}

fn find(command: &str, path: &OsStr) -> Option<PathBuf> {
    if !is_name(command) {
        return Some(command.into());
    }
    env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| candidates(&dir, command))
        .find(|file| runs(file))
}

#[cfg(unix)]
fn candidates(dir: &Path, command: &str) -> Vec<PathBuf> {
    vec![dir.join(command)]
}

#[cfg(unix)]
fn runs(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    file.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `npx` is `npx.cmd` there.
#[cfg(windows)]
fn candidates(dir: &Path, command: &str) -> Vec<PathBuf> {
    let ends = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let with = |end: &str| dir.join(format!("{command}{end}"));
    if Path::new(command).extension().is_some() {
        return vec![with("")];
    }
    ends.split(';').map(with).collect()
}

#[cfg(windows)]
fn runs(file: &Path) -> bool {
    file.is_file()
}

#[cfg(not(target_os = "macos"))]
async fn search_path(_again: bool) -> Option<OsString> {
    env::var_os("PATH")
}

#[cfg(target_os = "macos")]
use login::search_path;

#[cfg(target_os = "macos")]
mod login {
    use super::*;
    use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessSession};
    use std::{os::unix::ffi::OsStringExt as _, process::Stdio, time::Duration};
    use tokio::{io::AsyncReadExt as _, process::Command};

    const WAIT: Duration = Duration::from_secs(5);
    /// Around the PATH, apart from what the shell's own files print.
    const MARK: &str = "drifting-path-9f2c";

    /// The login shell's PATH, once it was read.
    static READ: tokio::sync::Mutex<Option<OsString>> = tokio::sync::Mutex::const_new(None);

    /// The login shell's PATH and what else the App's own has; without it,
    /// the places these programs are usually put in. `again` asks the shell
    /// once more.
    pub(super) async fn search_path(again: bool) -> Option<OsString> {
        let mut read = READ.lock().await;
        if again || read.is_none() {
            let shell = env::var_os("SHELL")
                .map(PathBuf::from)
                .filter(|shell| shell.is_absolute())
                .unwrap_or_else(|| "/bin/zsh".into());
            if let Some(path) = ask(&shell, WAIT).await {
                *read = Some(path);
            }
        }
        joined(read.as_deref(), env::var_os("PATH"), dirs::home_dir())
    }

    pub(super) fn joined(
        login: Option<&OsStr>,
        own: Option<OsString>,
        home: Option<PathBuf>,
    ) -> Option<OsString> {
        let mut places: Vec<PathBuf> = login.map(env::split_paths).into_iter().flatten().collect();
        places.extend(own.iter().flat_map(env::split_paths));
        if login.is_none() {
            places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
            let at_home = [".local/bin", ".cargo/bin", ".volta/bin", ".bun/bin"];
            places.extend(
                home.iter()
                    .flat_map(|home| at_home.map(|dir| home.join(dir))),
            );
        }
        let mut seen = std::collections::HashSet::new();
        places.retain(|place| place.is_absolute() && seen.insert(place.clone()));
        env::join_paths(places).ok()
    }

    /// Ends the shell and what it started, however the reading ends.
    struct Shell(Option<Box<dyn ChildWrapper>>);

    impl Drop for Shell {
        fn drop(&mut self) {
            if let Some(shell) = &mut self.0 {
                let _ = shell.start_kill();
            }
        }
    }

    /// The PATH `shell` has as a login shell. It is interactive as well: many
    /// authors set theirs in the file only such a shell reads. A session of
    /// its own keeps it off the terminal the App may have been started from.
    pub(super) async fn ask(shell: &Path, wait: Duration) -> Option<OsString> {
        let mut command = Command::new(shell);
        command
            .args(["-l", "-i", "-c"])
            .arg(format!(
                "/bin/echo {MARK}; /usr/bin/printenv PATH; /bin/echo {MARK}"
            ))
            .env_clear()
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for key in ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "PATH"] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
        if let Some(home) = dirs::home_dir() {
            command.current_dir(home);
        }
        let mut command = CommandWrap::from(command);
        command.wrap(ProcessSession);
        let mut child = command.spawn().ok()?;
        let out = child.stdout().take();
        let mut shell = Shell(Some(child));
        let mut out = out?;
        let read = async {
            let (mut said, mut some) = (Vec::new(), [0; 4096]);
            // Not to the end: what the shell's files leave running holds it
            // open.
            while said.len() < 1 << 20 {
                let n = out.read(&mut some).await.ok()?;
                said.extend_from_slice(&some[..n]);
                if let Some(path) = between(&said) {
                    return Some(OsString::from_vec(path.to_vec()));
                }
                if n == 0 {
                    break;
                }
            }
            None
        };
        let path = tokio::time::timeout(wait, read).await.ok().flatten();
        if let Some(mut child) = shell.0.take() {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
        }
        path
    }

    fn between(said: &[u8]) -> Option<&[u8]> {
        let mark = format!("{MARK}\n").into_bytes();
        let at = |said: &[u8]| said.windows(mark.len()).position(|part| part == mark);
        let rest = &said[at(said)? + mark.len()..];
        let path = rest[..at(rest)?].strip_suffix(b"\n")?;
        (!path.is_empty()).then_some(path)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt as _, time::Duration};

    fn program(dir: &Path, name: &str, text: &str) -> PathBuf {
        let file = dir.join(name);
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    /// MCP-028: the PATH is the login shell's, whatever its files print; one
    /// that says nothing or never comes back leaves the usual places.
    #[tokio::test]
    async fn the_path_is_the_login_shells_and_a_shell_that_hangs_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let shell = program(
            dir.path(),
            "shell",
            "#!/bin/sh\n[ \"$1$2$3\" = -l-i-c ] || exit 1\necho welcome\nPATH=/author/bin:/usr/bin\nexport PATH\nsleep 30 &\neval \"$4\"\n",
        );
        let told = login::ask(&shell, Duration::from_secs(5)).await;
        assert_eq!(told.as_deref(), Some(OsStr::new("/author/bin:/usr/bin")));
        let mute = program(dir.path(), "mute", "#!/bin/sh\nexit 0\n");
        assert_eq!(login::ask(&mute, Duration::from_secs(5)).await, None);
        let hung = program(
            dir.path(),
            "hung",
            &format!(
                "#!/bin/sh\necho $$ > {}/pid\nsleep 30\n",
                dir.path().display()
            ),
        );
        let began = std::time::Instant::now();
        assert_eq!(login::ask(&hung, Duration::from_millis(1500)).await, None);
        assert!(began.elapsed() < Duration::from_secs(10));
        let pid: i32 = fs::read_to_string(dir.path().join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: signal 0 only asks whether the process is there.
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the shell is gone");

        let home = Some(PathBuf::from("/Users/example/"));
        let own = Some(OsString::from("/usr/bin:/bin"));
        assert_eq!(
            login::joined(
                Some(OsStr::new("/author/bin:/usr/bin")),
                own.clone(),
                home.clone()
            ),
            Some("/author/bin:/usr/bin:/bin".into())
        );
        let usual = login::joined(None, own, home).unwrap();
        let usual: Vec<_> = env::split_paths(&usual).collect();
        assert_eq!(usual[..2], ["/usr/bin", "/bin"].map(PathBuf::from));
        for place in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Users/example/.local/bin",
        ] {
            assert!(usual.contains(&PathBuf::from(place)), "{place}");
        }
    }

    #[test]
    fn a_name_is_looked_up_and_a_path_is_taken_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let tool = program(dir.path(), "synthetic-tool", "#!/bin/sh\n");
        fs::write(dir.path().join("synthetic-text"), "").unwrap();
        let path = env::join_paths([Path::new("relative"), dir.path()]).unwrap();
        assert_eq!(find("synthetic-tool", &path), Some(tool.clone()));
        assert_eq!(find("synthetic-text", &path), None, "it does not run");
        assert_eq!(find("synthetic-gone", &path), None);
        assert_eq!(find(tool.to_str().unwrap(), OsStr::new("")), Some(tool));
        for name in ["npx", "uvx"] {
            assert!(is_name(name), "{name}");
        }
        for other in ["", "./npx", "bin/npx", "/usr/bin/env", ".."] {
            assert!(!is_name(other), "{other}");
        }
    }
}
