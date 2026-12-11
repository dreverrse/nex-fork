//! A CLI nex knows by name only.
//!
//! Detection, the Agents list, `nex-host spawn --kind` and the shim all work from a name,
//! a label and where the CLI keeps its home folder. What can't work without a module of its
//! own is reading the CLI's own files: session state, sub-agents, transcripts. Those come
//! back empty here, which the tracker already treats as "nothing to say yet" — the pane's
//! output is still what decides Working and Idle.
//!
//! Built-in presets are [`OPENCODE`](super::OPENCODE) and [`HERMES`](super::HERMES).
//! Anything else is a line in the user's `agents.conf` (see [`super::conf_path`]).

use std::path::{Path, PathBuf};

use crate::proto::SubAgent;
use crate::transcript::Printer;

use super::{AgentCli, Running};

pub struct Generic {
    /// What `nex-host` reports as `kind`, and the program's own name (`opencode`).
    pub kind: &'static str,
    /// What it's called on screen (`opencode`).
    pub label: &'static str,
    /// The variable naming its home folder (`OPENCODE_DATA`), if it has one.
    pub home_var: &'static str,
    /// The folder in the user's home (`local/share/opencode`), when the variable is unset.
    pub home_folder: &'static str,
}

impl AgentCli for Generic {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn label(&self) -> &'static str {
        self.label
    }

    /// No module, so nothing knows the script its package runs; the program's own name is
    /// the only spelling matched (`opencode`, not `bun /path/to/opencode`).
    fn script(&self) -> &'static str {
        self.kind
    }

    /// Its own name, or a path through a package folder of that name: `opencode`,
    /// `/usr/local/bin/opencode`, `node /usr/lib/opencode/bin/opencode`. Without a module
    /// there's no script path to match exactly, so a folder segment of the kind's name is
    /// the next best evidence — and the pane's output is what decides the state anyway.
    fn program_len(&self, argv: &[String]) -> Option<usize> {
        let named = |s: &str| super::base(s) == self.kind || s.contains(&format!("/{}/", self.kind));
        match argv {
            [runtime, script, ..] if matches!(super::base(runtime), "node" | "bun") => {
                named(script).then_some(2)
            }
            [first, ..] => named(first).then_some(1),
            [] => None,
        }
    }

    fn home_var(&self) -> &'static str {
        self.home_var
    }

    fn home_folder(&self) -> &'static str {
        self.home_folder
    }

    fn subagents(&self, _home: &Path, _agent: &Running, _now: u64) -> Vec<SubAgent> {
        Vec::new()
    }

    fn subagent_transcript(&self, _home: &Path, _agent: &Running, _id: &str) -> Option<PathBuf> {
        None
    }

    fn render(&self, _line: &serde_json::Value, _out: &mut Printer) {}

    fn transcript_title(&self, _path: &Path) -> Option<String> {
        None
    }
}
