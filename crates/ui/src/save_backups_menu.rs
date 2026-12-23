//! Re-exports for the `Saves >` submenu and direct save-backup actions backed
//! by `irori-backups-ui` via [`crate::hooks::backups`].

pub use crate::hooks::backups::{
    SyncSavesCallback, back_up_now, open_save_folder, populate_saves_submenu, toggle_auto_backup,
};
