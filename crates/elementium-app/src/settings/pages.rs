//! The settings screen's pages as data: what each row shows and how it can be changed.
//!
//! A feature describes its page as a list of [`Row`]s and publishes it with [`publish_rows`].
//! The screen draws whatever is published and turns the user's clicks and keys into
//! [`SettingEdited`] messages; it never reaches into a feature.

use bevy::prelude::*;

pub use photon_api::settings::{Control, Edit, Page, PageInfo, Row, RowAction};

/// Every page, in the order the screen lists them.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct SettingsPages {
    pages: Vec<Page>,
}

impl SettingsPages {
    /// Adds a page with no rows. Adding one whose id is taken changes nothing, and says so.
    pub fn add(&mut self, info: PageInfo) {
        if self.page(info.id).is_some() {
            tracing::warn!(
                page = info.id,
                "settings page added twice; keeping the first"
            );
            return;
        }
        let at = self
            .pages
            .partition_point(|page| (page.info.order, page.info.id) < (info.order, info.id));
        self.pages.insert(
            at,
            Page {
                info,
                rows: Vec::new(),
            },
        );
    }

    /// The pages in order.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// The page called `id`.
    #[must_use]
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|page| page.info.id == id)
    }

    /// Where the page called `id` is in the list.
    #[must_use]
    pub fn position(&self, id: &str) -> Option<usize> {
        self.pages.iter().position(|page| page.info.id == id)
    }

    /// Whether `rows` differ from what page `id` shows. False for a page never added.
    #[must_use]
    pub fn differs(&self, id: &str, rows: &[Row]) -> bool {
        self.page(id).is_some_and(|page| page.rows != rows)
    }

    /// Replaces page `id`'s rows. A page never added is left out, and that is logged, since
    /// its rows would never be seen.
    pub fn set_rows(&mut self, id: &str, rows: Vec<Row>) {
        if let Some(page) = self.pages.iter_mut().find(|page| page.info.id == id) {
            page.rows = rows;
        } else {
            tracing::warn!(page = id, "settings rows for a page never added");
        }
    }
}

/// Publishes page `id`'s rows, marking the pages changed only when the rows differ, so the
/// screen redraws only for a real change.
pub fn publish_rows(pages: &mut ResMut<SettingsPages>, id: &str, rows: Vec<Row>) {
    if pages.differs(id, &rows) {
        pages.set_rows(id, rows);
    }
}

/// The user changed row `row` of page `page`. The page's feature acts on it.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SettingEdited {
    pub page: &'static str,
    pub row: &'static str,
    pub edit: Edit,
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn info(id: &'static str, order: u16) -> PageInfo {
        PageInfo {
            id,
            title: id,
            order,
        }
    }

    #[test]
    fn pages_are_listed_by_order_then_id() {
        let mut pages = SettingsPages::default();
        pages.add(info("telemetry", 90));
        pages.add(info("account", 10));
        pages.add(info("calls", 30));
        pages.add(info("appearance", 30));
        let ids: Vec<_> = pages.pages().iter().map(|page| page.info.id).collect();
        assert_eq!(ids, ["account", "appearance", "calls", "telemetry"]);
        assert_eq!(pages.position("calls"), Some(2));
    }

    #[test]
    fn a_page_added_twice_keeps_the_first() {
        let mut pages = SettingsPages::default();
        pages.add(info("calls", 30));
        pages.add(PageInfo {
            title: "Other",
            ..info("calls", 5)
        });
        assert_eq!(pages.pages().len(), 1);
        assert_eq!(pages.page("calls").map(|page| page.info.order), Some(30));
    }

    #[test]
    fn rows_for_an_unknown_page_go_nowhere() {
        let mut pages = SettingsPages::default();
        pages.set_rows("nowhere", vec![Row::note("a", "A")]);
        assert!(pages.pages().is_empty());
        assert!(!pages.differs("nowhere", &[]));
    }

    #[test]
    fn publishing_the_same_rows_does_not_mark_the_pages_changed() {
        let mut app = App::new();
        app.init_resource::<SettingsPages>();
        app.world_mut()
            .resource_mut::<SettingsPages>()
            .add(info("calls", 30));
        let publish = |on: bool| {
            move |mut pages: ResMut<SettingsPages>| {
                publish_rows(&mut pages, "calls", vec![Row::toggle("glow", "Glow", on)]);
            }
        };
        app.add_systems(Update, publish(true));
        app.update();
        app.world_mut().clear_trackers();
        app.update();
        assert!(!app.world().resource_ref::<SettingsPages>().is_changed());
    }

    #[test]
    fn the_builders_fill_in_each_kind_of_row() {
        let row = Row::number("port", "Port", 8189, 1024..=65535)
            .hint("Where OBS sends to")
            .action("reset", "Reset");
        assert_eq!(
            row.control,
            Control::Number {
                value: 8189,
                min: 1024,
                max: 65535
            }
        );
        assert_eq!(row.hint.as_deref(), Some("Where OBS sends to"));
        assert_eq!(
            row.actions,
            [RowAction {
                id: "reset",
                label: "Reset".to_owned()
            }]
        );
        assert!(row.control.is_interactive());
        assert!(!Row::value("url", "URL", "x").control.is_interactive());
        assert!(!Row::note("help", "Help").control.is_interactive());
        assert_eq!(
            Row::choice("look", "Look", ["Glow", "Edge"], 1).control,
            Control::Choice {
                options: vec!["Glow".to_owned(), "Edge".to_owned()],
                selected: 1
            }
        );
    }
}
