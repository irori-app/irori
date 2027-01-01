use super::*;
impl LibraryView {
    pub(super) fn prepare_list_columns(
        &mut self,
        filter: &crate::filter::ViewFilter,
        available: f32,
    ) {
        let mut cols = self.ui_prefs.library_list_columns;
        if filter.sort == irori_services::LibrarySort::Score {
            cols.score = true;
        }
        if filter.install == crate::filter::InstallFilter::Installed {
            cols.status = false;
        }
        self.frame.list_columns = grid::list_columns_for(available, cols, self.frame.row_size);
        self.frame.list_widths = grid::list_widths(available, self.frame.list_columns);
        super::super::list_columns::adjust_widths(
            &mut self.frame.list_widths,
            self.frame.list_columns,
            available,
            grid::list_thumb_rem(self.frame.row_size),
            &self.ui_prefs.library_column_widths,
        );
        let used = self
            .frame
            .list_widths
            .iter()
            .zip(self.frame.list_columns)
            .filter(|(_, on)| *on)
            .map(|(w, _)| *w + grid::LIST_GAP_REM)
            .sum::<f32>();
        self.frame.title_width = (available - used).max(6.);
    }
}
