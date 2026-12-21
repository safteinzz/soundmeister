//! `soundmeister self`: the installed program itself.
//!
//! `self update` runs `cargo install`, and `self check` asks the registry for
//! the newest release through `cargo search`: no HTTP client is linked in, and
//! the answer comes from the registry `cargo install` would use.

use std::io::{self, IsTerminal, Write};
use std::process::{Command, ExitCode};

use anyhow::{Result, anyhow, bail};

const CRATE: &str = env!("CARGO_PKG_NAME");

/// What `self check` exits with when a newer release is out, and when the
/// registry could not tell.
const NEWER_OUT: u8 = 1;
const NO_ANSWER: u8 = 2;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Install the newest release from crates.io over this one
    ///   -y           do not ask first
    ///   --dry-run    print what would run and run nothing
    #[command(verbatim_doc_comment)]
    Update {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
        /// Print what would run and run nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Ask crates.io for a newer release, installing nothing: exit 0 when this is the newest, 1 when a newer one is out, 2 when crates.io gave no answer
    Check,
}

pub fn run(cmd: Cmd) -> ExitCode {
    let done = match cmd {
        Cmd::Update { yes, dry_run } => update(yes, dry_run).map(|()| ExitCode::SUCCESS),
        Cmd::Check => check().or_else(|error| {
            let _ = writeln!(io::stderr(), "error: {error:#}");
            Ok(ExitCode::from(NO_ANSWER))
        }),
    };
    done.unwrap_or_else(|error: anyhow::Error| {
        let _ = writeln!(io::stderr(), "error: {error:#}");
        ExitCode::FAILURE
    })
}

fn update(yes: bool, dry_run: bool) -> Result<()> {
    if !yes && !dry_run && !confirmed()? {
        say!("nothing installed");
        return Ok(());
    }
    say!("cargo install {CRATE} --force");
    if dry_run {
        return Ok(());
    }
    let status = Command::new("cargo")
        .args(["install", CRATE, "--force"])
        .status()
        .map_err(|_| no_cargo())?;
    if !status.success() {
        bail!(
            "`cargo install` failed, and what it said is above: the release installed before is still there"
        );
    }
    Ok(())
}

/// Whether the person at the terminal says yes. With no terminal there is
/// nobody to ask, which is an error and never a quiet no.
fn confirmed() -> Result<bool> {
    if !io::stdin().is_terminal() {
        bail!(
            "`self update` asks before it installs, and there is no terminal to ask on: add `-y`"
        );
    }
    let mut out = io::stdout().lock();
    let _ = write!(
        out,
        "install the newest {CRATE} from crates.io over this one? [y/N] "
    );
    let _ = out.flush();
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return Ok(false);
    }
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Says whether the newest release on crates.io is newer than this one.
/// Nothing is downloaded or written.
fn check() -> Result<ExitCode> {
    let current = env!("CARGO_PKG_VERSION");
    let latest = latest()?;
    if newer(&latest, current) {
        say!("{CRATE} {latest} is out, and this is {current}: `{CRATE} self update` installs it");
        Ok(ExitCode::from(NEWER_OUT))
    } else {
        say!("{CRATE} {current} is the newest release");
        Ok(ExitCode::SUCCESS)
    }
}

/// The newest release the registry lists. For a name that matches exactly,
/// `cargo search` prints `<crate> = "X.Y.Z"` first.
fn latest() -> Result<String> {
    let out = Command::new("cargo")
        .args(["search", CRATE, "--limit", "1"])
        .output()
        .map_err(|_| no_cargo())?;
    if !out.status.success() {
        let said: Vec<&str> = std::str::from_utf8(&out.stderr)
            .unwrap_or_default()
            .lines()
            .take(5)
            .collect();
        bail!("crates.io gave no answer:\n{}", said.join("\n"));
    }
    let printed = String::from_utf8_lossy(&out.stdout);
    let listed = format!("{CRATE} = \"");
    printed
        .lines()
        .find_map(|line| line.strip_prefix(&listed))
        .and_then(|rest| rest.split('"').next())
        .map(str::to_string)
        .ok_or_else(|| {
            anyhow!("crates.io lists no `{CRATE}`, so there is no release to compare with")
        })
}

/// Whether version `a` is above version `b`, number by number: as text, `0.9.9`
/// would be above `0.10.0`. A release is above its own pre-releases, whose
/// fields after the `-` count the same way, a word as zero.
fn newer(a: &str, b: &str) -> bool {
    let fields = |text: &str| -> Vec<u64> {
        text.split('.')
            .map(|field| field.parse().unwrap_or(0))
            .collect()
    };
    let rank = |version: &str| {
        let (numbers, pre) = version.split_once('-').unwrap_or((version, ""));
        (fields(numbers), pre.is_empty(), fields(pre))
    };
    rank(a) > rank(b)
}

fn no_cargo() -> anyhow::Error {
    anyhow!("`cargo` could not be run: install it from https://rustup.rs, or put it on `PATH`")
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn a_release_is_newer_by_its_numbers_and_never_by_its_text() {
        assert!(
            newer("0.10.0", "0.9.9"),
            "0.10.0 is above 0.9.9, though not as text"
        );
        assert!(
            !newer("0.9.9", "0.10.0"),
            "0.9.9 is below 0.10.0, though not as text"
        );
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("0.4.3", "0.4.2"));
    }

    #[test]
    fn the_same_release_or_an_older_one_is_not_newer() {
        assert!(!newer("0.4.2", "0.4.2"));
        assert!(!newer("0.4.1", "0.4.2"));
        assert!(!newer("0.3.9", "0.4.0"));
    }

    #[test]
    fn a_release_is_newer_than_its_own_pre_releases() {
        assert!(
            newer("0.2.0", "0.2.0-rc.1"),
            "a pre-release hid the release it led to"
        );
        assert!(
            !newer("0.2.0-rc.1", "0.2.0"),
            "a pre-release was taken for newer than its release"
        );
        assert!(newer("0.2.0-rc.2", "0.2.0-rc.1"));
        assert!(newer("0.2.1-rc.1", "0.2.0"));
    }
}
