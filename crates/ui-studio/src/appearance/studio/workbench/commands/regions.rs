use super::*;
use scenes::Region;
pub(super) const REGIONS: [Region; 6] = [
    Region::Feature,
    Region::Details,
    Region::Recent,
    Region::Favourites,
    Region::Installed,
    Region::Space,
];
pub(super) fn metadata(k: Kind) -> bool {
    matches!(k, Kind::Badges | Kind::Filters | Kind::Information)
}
impl Inspector<'_> {
    pub(super) fn board(&self) -> bool {
        self.surface.id == "desktop.library" && self.resolved.board_enabled()
    }
    pub(super) fn region_tools(&self, rows: &mut Vec<Row>) {
        if self.surface.id == "desktop.library" {
            for choices in REGIONS.chunks(3) {
                rows.push(
                    choices
                        .iter()
                        .map(|&r| {
                            self.op(
                                format!(
                                    "+ {}",
                                    crate::host::pack_theme::studio_art::region_title(r)
                                ),
                                Edit::AddRegion(r),
                            )
                        })
                        .collect(),
                );
            }
        }
        if matches!(self.surface.id, "desktop.game" | "desktop.library")
            && self.node.kind.container()
            && self.node.id != self.root.id
        {
            rows.push(vec![self.op(t("addons.studio.ungroup"), Edit::Ungroup)]);
        }
    }
}
