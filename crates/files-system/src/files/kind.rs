//! The type filter. The index keeps no type, so the extension decides.
//! Follows Tinycast's `Sources/FileIndexing/Model/FileSearchFilter.swift` (AGPL-3.0).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Filter {
    #[default]
    All,
    Folders,
    Documents,
    Images,
    Audio,
    Videos,
    Archives,
}

const DOCUMENTS: &[&str] = &[
    "txt", "md", "rtf", "pdf", "doc", "docx", "dot", "dotx", "odt", "pages", "xls", "xlsx", "xlsm", "ods", "csv", "tsv",
    "numbers", "ppt", "pptx", "odp", "key", "epub", "tex", "log", "json", "xml", "yml", "yaml", "toml", "ini", "cfg",
    "html", "htm", "css", "js", "jsx", "ts", "tsx", "vue", "py", "rs", "c", "h", "cpp", "hpp", "cs", "java", "kt", "go",
    "rb", "php", "swift", "sh", "ps1", "bat", "cmd", "sql", "one", "msg", "eml",
];
const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico", "tif", "tiff", "heic", "heif", "avif", "psd", "raw", "cr2",
    "cr3", "nef", "arw", "dng", "jfif",
];
const AUDIO: &[&str] = &["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff", "aif", "mid", "midi"];
const VIDEOS: &[&str] = &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "flv", "3gp", "m2ts"];
const ARCHIVES: &[&str] = &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab", "iso", "jar"];

impl Filter {
    pub fn accepts(self, name: &str, is_dir: bool) -> bool {
        let list = match self {
            Self::All => return true,
            Self::Folders => return is_dir,
            Self::Documents => DOCUMENTS,
            Self::Images => IMAGES,
            Self::Audio => AUDIO,
            Self::Videos => VIDEOS,
            Self::Archives => ARCHIVES,
        };
        !is_dir && name.rsplit_once('.').is_some_and(|(_, ext)| list.iter().any(|e| ext.eq_ignore_ascii_case(e)))
    }
}

#[test]
fn filters() {
    assert!(Filter::Images.accepts("a.PNG", false) && !Filter::Images.accepts("a.png", true));
    assert!(!Filter::Documents.accepts("pdf", false) && Filter::Folders.accepts("v1.2", true));
}
