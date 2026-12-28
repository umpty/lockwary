use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Severity {
    Look,
    Strong,
}

impl Severity {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Severity::Look => "LOOK",
            Severity::Strong => "STRONG",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Check {
    ChecksumChanged,
    ChecksumRemoved,
    SourceMoved,
    SourceMovedMany,
    NewHost,
    Insecure,
    CommitChanged,
    FileChanged,
    FileAdded,
    InstallScript,
    Plugin,
    Mismatch,
    Ambiguous,
    Unneeded,
    Lookalike,
    PatchChanged,
    SettingChanged,
    AcceptChanged,
    Dependencies,
    Downgrade,
}

pub(crate) const CHECKS: [Check; 20] = [
    Check::ChecksumChanged,
    Check::ChecksumRemoved,
    Check::SourceMoved,
    Check::SourceMovedMany,
    Check::NewHost,
    Check::Insecure,
    Check::CommitChanged,
    Check::FileChanged,
    Check::FileAdded,
    Check::InstallScript,
    Check::Plugin,
    Check::Mismatch,
    Check::Ambiguous,
    Check::Unneeded,
    Check::Lookalike,
    Check::PatchChanged,
    Check::SettingChanged,
    Check::AcceptChanged,
    Check::Dependencies,
    Check::Downgrade,
];

impl Check {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Check::ChecksumChanged => "checksum-changed",
            Check::ChecksumRemoved => "checksum-removed",
            Check::SourceMoved => "source-moved",
            Check::SourceMovedMany => "source-moved-many",
            Check::NewHost => "new-host",
            Check::Insecure => "insecure-source",
            Check::CommitChanged => "commit-changed",
            Check::FileChanged => "file-changed",
            Check::FileAdded => "file-added",
            Check::InstallScript => "install-script",
            Check::Plugin => "plugin",
            Check::Mismatch => "mismatch",
            Check::Ambiguous => "ambiguous",
            Check::Unneeded => "unneeded",
            Check::Lookalike => "lookalike",
            Check::PatchChanged => "patch-changed",
            Check::SettingChanged => "setting-changed",
            Check::AcceptChanged => "accept-changed",
            Check::Dependencies => "dependencies-changed",
            Check::Downgrade => "downgrade",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Check> {
        CHECKS.into_iter().find(|check| check.id() == id)
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Check::ChecksumChanged => "Same version, other checksum",
            Check::ChecksumRemoved => "Checksum removed",
            Check::SourceMoved => "Package comes from another source",
            Check::SourceMovedMany => "Many packages moved to another source",
            Check::NewHost => "New package from a source nothing else uses",
            Check::Insecure => "Package is fetched without TLS",
            Check::CommitChanged => "Same version, other commit",
            Check::FileChanged => "Same file name, other checksum",
            Check::FileAdded => "New file under an old version",
            Check::InstallScript => "Runs a script at installation",
            Check::Plugin => "Runs code inside the package manager",
            Check::Mismatch => "An entry contradicts itself",
            Check::Ambiguous => "Read differently by manager and tool",
            Check::Unneeded => "Added, and nothing asks for it",
            Check::Lookalike => "Name looks like another package",
            Check::PatchChanged => "A patch changes what is installed",
            Check::SettingChanged => "A setting changes what is installed",
            Check::AcceptChanged => "The list of accepted findings changed",
            Check::Dependencies => "Same version, and now it needs a new package",
            Check::Downgrade => "An older version than any before",
        }
    }

    pub(crate) fn cwe(self) -> &'static str {
        match self {
            Check::ChecksumChanged
            | Check::ChecksumRemoved
            | Check::FileChanged
            | Check::Mismatch => "CWE-494",
            Check::SourceMoved
            | Check::SourceMovedMany
            | Check::NewHost
            | Check::CommitChanged
            | Check::Lookalike => "CWE-829",
            Check::Insecure => "CWE-319",
            Check::InstallScript | Check::Plugin | Check::PatchChanged | Check::SettingChanged => {
                "CWE-506"
            }
            Check::FileAdded
            | Check::Unneeded
            | Check::AcceptChanged
            | Check::Dependencies
            | Check::Downgrade => "CWE-1357",
            Check::Ambiguous => "CWE-436",
        }
    }

    pub(crate) fn how_to_verify(self) -> &'static str {
        match self {
            Check::ChecksumChanged | Check::ChecksumRemoved | Check::FileChanged => {
                "Download the version from the old and from the new source and compare the files"
            }
            Check::SourceMoved | Check::SourceMovedMany | Check::NewHost | Check::Insecure => {
                "Look for the change in the manifest or the registry settings that explains the address"
            }
            Check::CommitChanged => {
                "Compare the two commits in the repository and look for a moved tag"
            }
            Check::FileAdded => "Compare the new file with the ones that were there",
            Check::InstallScript => "Read the install script in the package before it runs",
            Check::Plugin => "Read the plugin code before it runs in the package manager",
            Check::Mismatch | Check::Ambiguous => "Open the file at the line shown",
            Check::Unneeded => {
                "Search the lock file and the manifest for what asks for the package"
            }
            Check::Lookalike => "Compare the two names letter by letter",
            Check::PatchChanged | Check::SettingChanged => {
                "Read the patch or setting in the manifest"
            }
            Check::AcceptChanged => "Compare the accept file on the base with the one on the head",
            Check::Dependencies => {
                "Read the dependencies of the package in the registry, they cannot change for one version"
            }
            Check::Downgrade => {
                "Look for the reason in the manifest and in the history of the package"
            }
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.id())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) reason: String,
    pub(crate) until: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) check: Check,
    pub(crate) severity: Severity,
    pub(crate) file: String,
    pub(crate) package: String,
    pub(crate) version: String,
    pub(crate) line: u32,
    pub(crate) message: String,
    pub(crate) before: String,
    pub(crate) after: String,
    pub(crate) accepted: Option<Accepted>,
}

impl Finding {
    pub(crate) fn key(&self) -> (String, String, String, String, String) {
        (
            self.file.clone(),
            self.check.id().to_owned(),
            self.package.clone(),
            self.version.clone(),
            self.after.clone(),
        )
    }
}
