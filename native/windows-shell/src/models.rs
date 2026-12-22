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
