//! Editor right-click menu built from contextMenu.xml (Notepad++
//! `ContextMenu` + `NppParameters::getContextMenuFromXmlTree`).

use std::path::PathBuf;

/// The user's contextMenu.xml (created from the built-in one on first use).
pub fn user_file() -> PathBuf {
    crate::config::config_dir().join("contextMenu.xml")
}
