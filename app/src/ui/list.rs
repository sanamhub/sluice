//! Bringing a list model up to date in place, so a row keeps its focus and its animation when
//! another row changes: changed rows are set, new ones inserted, gone ones removed.

use std::hash::Hash;

use slint::{Model, VecModel};

/// Makes `model` equal to `wanted`, row by row, matching rows by `key`.
pub fn sync<T, K>(model: &VecModel<T>, wanted: &[T], key: impl Fn(&T) -> K)
where
    T: Clone + PartialEq + 'static,
    K: Eq + Hash,
{
    let keep: std::collections::HashSet<K> = wanted.iter().map(&key).collect();
    for at in (0..model.row_count()).rev() {
        if model
            .row_data(at)
            .is_some_and(|row| !keep.contains(&key(&row)))
        {
            model.remove(at);
        }
    }
    for (at, row) in wanted.iter().enumerate() {
        let here = model.row_data(at);
        match here {
            Some(here) if key(&here) == key(row) => {
                if here != *row {
                    model.set_row_data(at, row.clone());
                }
            }
            _ => {
                // The row is further down, so it moved: it leaves there and comes in here.
                let wanted_key = key(row);
                let later = (at + 1..model.row_count())
                    .find(|&i| model.row_data(i).is_some_and(|r| key(&r) == wanted_key));
                if let Some(later) = later {
                    model.remove(later);
                }
                model.insert(at, row.clone());
            }
        }
    }
    while model.row_count() > wanted.len() {
        model.remove(model.row_count() - 1);
    }
}

#[cfg(test)]
mod tests {
    use slint::{Model, VecModel};

    use super::sync;

    fn rows(model: &VecModel<(u64, &'static str)>) -> Vec<(u64, &'static str)> {
        model.iter().collect()
    }

    #[test]
    fn rows_are_set_inserted_moved_and_removed_in_place() {
        let model = VecModel::from(vec![(3, "c"), (2, "b"), (1, "a")]);
        sync(&model, &[(4, "d"), (3, "c"), (2, "B"), (1, "a")], |r| r.0);
        assert_eq!(rows(&model), [(4, "d"), (3, "c"), (2, "B"), (1, "a")]);
        sync(&model, &[(4, "d"), (2, "B")], |r| r.0);
        assert_eq!(rows(&model), [(4, "d"), (2, "B")]);
        sync(&model, &[(2, "B"), (4, "d"), (5, "e")], |r| r.0);
        assert_eq!(rows(&model), [(2, "B"), (4, "d"), (5, "e")]);
        sync(&model, &[], |r| r.0);
        assert_eq!(model.row_count(), 0);
    }
}
