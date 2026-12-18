//! User Defined Language integration: Language ▸ User Defined Language
//! menu, applying a UDL to a document, and the UDL dialog (Notepad++
//! `UserDefineDialog`).

use crate::app::App;
use crate::cmd;
use objc2_app_kit::{NSMenu, NSMenuItem};

impl App {
    pub(crate) fn show_udl_dialog(&mut self) {}
    pub(crate) fn reload_udls(&mut self) {}
    pub(crate) fn set_udl_by_index(&mut self, _i: usize) {}

    /// Language ▸ User Defined Language submenu.
    pub(crate) fn fill_udl_menu(&self, menu: &NSMenu) {
        let mtm = self.mtm;
        menu.removeAllItems();
        menu.addItem(&crate::menu::make_item(mtm, "Define your language…", cmd::SETTINGS_UDL, "", Default::default()));
        menu.addItem(&crate::menu::make_item(mtm, "Open User Defined Language folder…", cmd::LANG_UDL_FOLDER, "", Default::default()));
        if !self.udls.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let cur = self.docs.get(self.cur).and_then(|d| d.udl.clone());
        for (i, u) in self.udls.iter().enumerate() {
            let item = crate::menu::make_item(mtm, &u.name, cmd::LANG_UDL_BASE + i as isize, "", Default::default());
            if cur.as_deref() == Some(u.name.as_str()) {
                item.setState(1);
            }
            menu.addItem(&item);
        }
    }
}
