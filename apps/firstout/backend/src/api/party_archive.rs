//! Archiving customers and suppliers: the query and body both lists share.

use crate::{input, text_enum};

text_enum! {
    pub enum ArchiveFilter: Literal { No = "false", Yes = "true", All = "all" }
}

impl ArchiveFilter {
    /// `None` keeps both, Python's `get_archive_filter`.
    pub fn is_archived(self) -> Option<bool> {
        match self {
            Self::No => Some(false),
            Self::Yes => Some(true),
            Self::All => None,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct ArchiveQuery {
        pub archived: ArchiveFilter = ArchiveFilter::No;
    }
}

input! {
    #[derive(Debug)]
    pub struct PartyArchiveUpdate {
        pub is_archived: bool;
    }
    strict
}
