/// Why a lock file could not be judged. Never "nothing found".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// The file is damaged: a merge conflict, a syntax error, a limit.
    Broken { why: String, line: Option<u32> },
    /// More than the limits on size, depth or number of values allow.
    Limit { why: String },
    /// A format or version this program does not know.
    Unknown { why: String },
}

impl Unreadable {
    pub(crate) fn broken(why: impl Into<String>, line: u32) -> Self {
        Unreadable::Broken {
            why: why.into(),
            line: (line > 0).then_some(line),
        }
    }

    pub(crate) fn broken_somewhere(why: impl Into<String>) -> Self {
        Unreadable::Broken {
            why: why.into(),
            line: None,
        }
    }

    pub(crate) fn limit(why: impl Into<String>) -> Self {
        Unreadable::Limit { why: why.into() }
    }

    pub(crate) fn unknown(why: impl Into<String>) -> Self {
        Unreadable::Unknown { why: why.into() }
    }
}
