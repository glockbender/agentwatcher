//! What several windows do with their lists' models.

use slint::{Model, ModelRc, SharedString, VecModel};

/// Makes `model` hold `items`, touching only those that differ: a row that stays keeps what its
/// markup holds, a press under way included.
pub fn change_in_place<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
    while model.row_count() > items.len() {
        model.remove(model.row_count() - 1);
    }
    for (index, item) in items.into_iter().enumerate() {
        match model.row_data(index) {
            Some(standing) if standing == item => {}
            Some(_) => model.set_row_data(index, item),
            None => model.push(item),
        }
    }
}

/// `lines` put into the window's list: row by row where the list keeps its length, so a list,
/// a panel or a tooltip open on it stays through the clock's refresh each second; or a new list,
/// which the caller sets.
pub fn refreshed<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    lines: Vec<T>,
) -> Option<ModelRc<T>> {
    if current.row_count() != lines.len() {
        return Some(ModelRc::new(VecModel::from(lines)));
    }
    for (index, line) in lines.into_iter().enumerate() {
        if current.row_data(index).as_ref() != Some(&line) {
            current.set_row_data(index, line);
        }
    }
    None
}

/// A list of texts for a window.
pub fn strings<T: Into<SharedString>>(texts: impl IntoIterator<Item = T>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        texts.into_iter().map(Into::into).collect::<Vec<_>>(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_changes_only_the_lines_that_differ() {
        let model = VecModel::from(vec![1, 2, 3]);
        change_in_place(&model, vec![1, 5]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5]);
        change_in_place(&model, vec![1, 5, 7]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5, 7]);
    }
}
