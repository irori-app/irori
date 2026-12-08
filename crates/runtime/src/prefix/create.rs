use anyhow::Result;
use irori_core::{AppSettings, GameInfo, GameSettings, OpContext};

use super::{
    CreatedPrefix, ensure_prefix_games_dir, sanitized_game_folder_name, validate_prefix_path,
    validate_resolved_prefix_path, verify_prefix,
};

/// Create and initialize a Wine prefix ahead of launch (without requiring a
/// saved game or executable yet), ensuring `drive_c` and
/// `<drive_c>/Games/<sanitized_title>` exist.
pub async fn create_wine_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    title: &str,
    ctx: &OpContext,
) -> Result<CreatedPrefix> {
    anyhow::ensure!(
        !cfg!(windows),
        "Wine prefixes are only used on Linux and macOS"
    );
    let _folder = sanitized_game_folder_name(title)?;
    let game = GameInfo {
        title: title.trim().to_string(),
        ..Default::default()
    };
    let mut validated_settings = settings.clone();
    if !validated_settings.wine_prefix.trim().is_empty() {
        let validated = validate_prefix_path(&validated_settings.wine_prefix)?;
        validated_settings.wine_prefix = validated.to_string_lossy().into_owned();
    } else {
        validate_resolved_prefix_path(&crate::default_prefix(app, &game))?;
    }
    let wc = crate::wine_context(app, &validated_settings, &game, ctx, false).await?;
    validate_resolved_prefix_path(&wc.prefix)?;
    let effective = crate::with_wine(&validated_settings, &wc.wine);
    let newly_initialized = Box::pin(verify_prefix(app, &effective, &wc, ctx)).await?;
    let (drive_c, games_dir) = ensure_prefix_games_dir(&wc.wine_prefix_dir(), title).await?;
    Ok(CreatedPrefix {
        prefix: wc.prefix,
        drive_c,
        games_dir,
        newly_initialized,
    })
}
