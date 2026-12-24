//! The files being saved now, and how much of each has arrived.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::media::Download;
use photon_api::observable::Observable;
use photon_client::FetchWatch;

use crate::request_ui_wake;

type List = Observable<Vec<Download>>;

/// Every download under way, by a number of its own: two may share a name.
#[derive(Debug, Default)]
struct Running {
    next: u64,
    files: Vec<(u64, Download)>,
}

/// The list a GUI shows.
#[derive(Debug)]
pub struct Downloads {
    running: Mutex<Running>,
    list: Arc<List>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            running: Mutex::default(),
            list: Arc::new(Observable::new(Vec::new(), request_ui_wake)),
        }
    }
}

impl Downloads {
    pub fn list(&self) -> Arc<List> {
        Arc::clone(&self.list)
    }

    /// List the file `name`. It leaves the list when the value returned is dropped.
    pub fn start(this: &Arc<Self>, name: Arc<str>) -> Listed {
        let id = this.change(|running| {
            let id = running.next;
            running.next = id.wrapping_add(1);
            running.files.push((
                id,
                Download {
                    name,
                    percent: None,
                    size: None,
                },
            ));
            (id, true)
        });
        Listed {
            downloads: Arc::clone(this),
            id,
        }
    }

    /// Change the list, and publish it when `change` says the user would see a difference.
    fn change<T>(&self, change: impl FnOnce(&mut Running) -> (T, bool)) -> T {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let (value, news) = change(&mut running);
        if news {
            // Published under the lock, so two downloads cannot swap their updates.
            self.list
                .publish(running.files.iter().map(|(_, file)| file.clone()).collect());
        }
        value
    }

    /// Whole percents only: a large file arrives in thousands of pieces.
    fn arrived(&self, id: u64, read: u64, size: Option<u64>) {
        self.change(|running| {
            let Some((_, file)) = running.files.iter_mut().find(|(other, _)| *other == id) else {
                return ((), false);
            };
            let percent = size.and_then(|size| percent(read, size));
            let news = file.percent != percent || file.size != size;
            file.percent = percent;
            file.size = size;
            ((), news)
        });
    }
}

fn percent(read: u64, size: u64) -> Option<u8> {
    let percent = read.saturating_mul(100).checked_div(size)?.min(100);
    u8::try_from(percent).ok()
}

/// One file's place in the list.
#[derive(Debug)]
pub struct Listed {
    downloads: Arc<Downloads>,
    id: u64,
}

impl Listed {
    /// Tell the list how much has arrived.
    pub fn watch(&self) -> FetchWatch {
        let downloads = Arc::clone(&self.downloads);
        let id = self.id;
        Arc::new(move |read, size| downloads.arrived(id, read, size))
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        self.downloads.change(|running| {
            running.files.retain(|(id, _)| *id != self.id);
            ((), true)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(downloads: &Downloads) -> Vec<String> {
        downloads
            .list
            .snapshot()
            .iter()
            .map(Download::line)
            .collect()
    }

    #[test]
    fn each_file_is_listed_with_how_far_it_is_until_it_is_dropped() {
        let downloads = Arc::new(Downloads::default());
        let first = Downloads::start(&downloads, "a.pdf".into());
        let second = Downloads::start(&downloads, "a.pdf".into());
        first.watch()(500, Some(1000));
        second.watch()(1, None);
        assert_eq!(lines(&downloads), ["Saving a.pdf… 50% of 1.0 KB", "Saving a.pdf…"]);
        let late = first.watch();
        drop(first);
        late(1000, Some(1000));
        assert_eq!(lines(&downloads), ["Saving a.pdf…"]);
        drop(second);
        assert!(lines(&downloads).is_empty());
    }

    #[test]
    fn pieces_within_one_percent_do_not_wake_the_gui() {
        let downloads = Arc::new(Downloads::default());
        let file = Downloads::start(&downloads, "a.pdf".into());
        let watch = file.watch();
        let before = downloads.list.version();
        for read in 0..=100_000 {
            watch(read, Some(100_000));
        }
        assert_eq!(downloads.list.version() - before, 101);
    }

    #[test]
    fn an_empty_file_and_one_larger_than_promised_have_a_sane_percent() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(300, 200), Some(100));
    }
}
