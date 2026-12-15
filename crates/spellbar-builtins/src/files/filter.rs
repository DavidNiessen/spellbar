//! The kind dropdown of file lists.

use spellbar_core::DropdownOption;
use spellbar_core::protocol::SearchDropdown;
use spellbar_platform::files::FileKind;

/// Dropdown value for every kind.
pub(crate) const ALL_KINDS: &str = "all";

/// The kinds the dropdown filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KindFilter {
    Documents,
    Images,
    Media,
    Code,
    Archives,
    Folders,
}

impl KindFilter {
    pub(crate) const ALL: [Self; 6] = [
        Self::Documents,
        Self::Images,
        Self::Media,
        Self::Code,
        Self::Archives,
        Self::Folders,
    ];

    pub(crate) fn value(self) -> &'static str {
        match self {
            Self::Documents => "documents",
            Self::Images => "images",
            Self::Media => "media",
            Self::Code => "code",
            Self::Archives => "archives",
            Self::Folders => "folders",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Documents => "Documents",
            Self::Images => "Images",
            Self::Media => "Audio & Video",
            Self::Code => "Code",
            Self::Archives => "Archives",
            Self::Folders => "Folders",
        }
    }

    /// The filter for a dropdown value; `None` for every kind.
    pub(crate) fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|filter| filter.value() == value)
    }

    /// The kinds the filter lets through.
    pub(crate) fn kinds(self) -> &'static [FileKind] {
        match self {
            Self::Documents => &[FileKind::Document],
            Self::Images => &[FileKind::Image],
            Self::Media => &[FileKind::Audio, FileKind::Video],
            Self::Code => &[FileKind::Code],
            Self::Archives => &[FileKind::Archive],
            Self::Folders => &[FileKind::Folder],
        }
    }

    pub(crate) fn accepts(self, kind: FileKind) -> bool {
        self.kinds().contains(&kind)
    }

    /// The search bar dropdown with `selected` chosen.
    pub(crate) fn dropdown(selected: Option<Self>) -> SearchDropdown {
        SearchDropdown {
            tooltip: "Kind".into(),
            options: std::iter::once(DropdownOption::new(ALL_KINDS, "All kinds"))
                .chain(
                    Self::ALL
                        .into_iter()
                        .map(|filter| DropdownOption::new(filter.value(), filter.title())),
                )
                .collect(),
            value: selected.map_or(ALL_KINDS, Self::value).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_group_kinds() {
        assert!(KindFilter::Media.accepts(FileKind::Audio));
        assert!(KindFilter::Media.accepts(FileKind::Video));
        assert!(!KindFilter::Documents.accepts(FileKind::Code));
        for filter in KindFilter::ALL {
            assert_eq!(KindFilter::from_value(filter.value()), Some(filter));
        }
        assert_eq!(KindFilter::from_value(ALL_KINDS), None);
        let dropdown = KindFilter::dropdown(Some(KindFilter::Code));
        assert_eq!(dropdown.value, "code");
        assert_eq!(dropdown.options.len(), 7);
    }
}
