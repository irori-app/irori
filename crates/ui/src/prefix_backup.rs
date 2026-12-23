//! Re-exports for Wine/Proton prefix backup, restore, and snapshot dialogs
//! backed by `irori-backups-ui` via [`crate::hooks::backups`].

pub use crate::hooks::backups::{
    backup_filename, open_backup_game_prefix_dialog, open_backup_prefix_dialog,
    open_game_prefix_snapshots_dialog, open_prefix_snapshots_dialog,
    open_restore_game_prefix_picker, open_restore_prefix_dialog, open_restore_prefix_picker,
};
