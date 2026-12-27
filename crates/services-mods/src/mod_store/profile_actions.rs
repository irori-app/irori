use super::*;

impl Svc<'_> {
    // ---- Profiles & Play Vanilla ----

    pub async fn create_mod_profile(&self, id: &GameId, name: String) -> Result<ModProfile> {
        let mut created = None;
        self.edit_mods(id, |list| match profiles::create_profile(list, &name) {
            Ok(p) => {
                created = Some(p);
                true
            }
            Err(_) => false,
        })
        .await?;
        created.context("profile name cannot be empty")
    }

    pub async fn switch_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::switch_profile(list, &profile_id) {
                Ok(()) => true,
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        Ok(())
    }

    pub async fn delete_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::delete_profile(list, &profile_id) {
                Ok(()) => true,
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        Ok(())
    }

    pub async fn export_mod_profile(&self, id: &GameId) -> Result<String> {
        let lib = ModLibrary::for_game(id);
        let list = lib.load()?;
        profiles::export_profile_json(&list, list.active_profile.as_deref())
    }

    pub async fn import_mod_profile(&self, id: &GameId, json: String) -> Result<ModProfile> {
        let mut result = None;
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::import_profile_json(list, &json) {
                Ok(p) => {
                    result = Some(p);
                    true
                }
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        result.context("failed to import profile")
    }
}
