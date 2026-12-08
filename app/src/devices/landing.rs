//! The deliveries landing in the inbox now, by the listener's id for each: the window's row for it
//! and the path it lands at.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::rows::End;

/// What a row says when its end was among the reports the app missed.
const LOST: &str = "Sluice lost track of this delivery. Look for it in your received-files folder.";

#[derive(Default)]
pub struct Landing {
    rows: HashMap<u64, (u64, PathBuf)>,
}

impl Landing {
    /// A delivery started landing at `path`, shown as `row`.
    pub fn started(&mut self, id: u64, row: u64, path: PathBuf) {
        self.rows.insert(id, (row, path));
    }

    /// The row of the delivery `id`, while it lands.
    pub fn row(&self, id: u64) -> Option<u64> {
        self.rows.get(&id).map(|&(row, _)| row)
    }

    /// The delivery `id` ended: its row and how, if it was landing.
    pub fn ended(&mut self, id: u64, error: Option<String>) -> Option<(u64, End)> {
        let (row, path) = self.rows.remove(&id)?;
        let end = match error {
            None => End::Received(path),
            Some(message) => End::Failed {
                cancelled: false,
                message,
            },
        };
        Some((row, end))
    }

    /// Ends every delivery after reports were missed or the listener stopped, so no row is left
    /// moving and no count stays up.
    pub fn lost(&mut self) -> Vec<(u64, End)> {
        self.rows
            .drain()
            .map(|(_, (row, _))| {
                let end = End::Failed {
                    cancelled: false,
                    message: LOST.to_string(),
                };
                (row, end)
            })
            .collect()
    }

    /// How many deliveries are landing.
    pub fn count(&self) -> usize {
        self.rows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_end_closes_its_row_and_missed_reports_close_the_rest() {
        let mut landing = Landing::default();
        landing.started(7, 1, PathBuf::from("inbox/a"));
        landing.started(8, 2, PathBuf::from("inbox/b"));
        landing.started(9, 3, PathBuf::from("inbox/c"));
        assert_eq!(landing.count(), 3);
        assert_eq!(landing.row(8), Some(2));

        let Some((row, End::Received(path))) = landing.ended(7, None) else {
            panic!("a clean end is a receive");
        };
        assert_eq!((row, path), (1, PathBuf::from("inbox/a")));
        assert!(landing.ended(7, None).is_none());
        assert!(matches!(
            landing.ended(8, Some("full".to_string())),
            Some((2, End::Failed { .. }))
        ));

        let lost = landing.lost();
        assert_eq!(lost.len(), 1);
        assert!(matches!(&lost[0], (3, End::Failed { message, .. }) if message == LOST));
        assert_eq!(landing.count(), 0);
        assert!(landing.row(9).is_none());
    }
}
