//! The widget's rows as its window holds them: one model for as long as the app runs, changed in
//! place. A new model each second made the window drop every row and make it again, and for a few
//! milliseconds a screen reader found an empty list: 8 of 1633 reads in 40 seconds (Measured on
//! Windows 10.0.22621).

use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};

use crate::ui::{Cell, Row, Widget};

pub struct LiveRows(Rc<VecModel<Row>>);

impl LiveRows {
    /// An empty list, shown by `widget` from here on.
    pub fn new(widget: &Widget) -> Self {
        let rows = Rc::new(VecModel::default());
        widget.set_rows(ModelRc::from(rows.clone()));
        Self(rows)
    }

    /// Makes the list say `rows`: what is as it was is not touched.
    pub fn show(&self, rows: Vec<Row>) {
        let rows = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| keeping_cells(self.0.row_data(index), row))
            .collect();
        change_in_place(&self.0, rows);
    }
}

/// `row` with the cells' model of the row that stands in its place, brought up to date: two models
/// are equal only when they are the same one.
fn keeping_cells(standing: Option<Row>, row: Row) -> Row {
    let Some(standing) = standing else {
        return row;
    };
    let Some(cells) = standing.cells.as_any().downcast_ref::<VecModel<Cell>>() else {
        return row;
    };
    change_in_place(cells, row.cells.iter().collect());
    Row {
        cells: standing.cells.clone(),
        ..row
    }
}

fn change_in_place<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row(spoken: &str, texts: &[&str]) -> Row {
        let cells: Vec<Cell> = texts
            .iter()
            .map(|text| Cell {
                text: (*text).into(),
                ..Cell::default()
            })
            .collect();
        Row {
            cells: ModelRc::new(VecModel::from(cells)),
            spoken: spoken.into(),
            ..Row::default()
        }
    }

    fn said(rows: &LiveRows) -> Vec<(String, Vec<String>)> {
        rows.0
            .iter()
            .map(|row| {
                let texts = row.cells.iter().map(|cell| cell.text.to_string());
                (row.spoken.to_string(), texts.collect())
            })
            .collect()
    }

    #[test]
    fn rows_change_in_place_and_keep_their_cells_models() {
        let rows = LiveRows(Rc::new(VecModel::default()));
        rows.show(vec![row("a", &["1s", "a"]), row("b", &["9s"])]);
        let before = rows.0.row_data(0).unwrap().cells;

        rows.show(vec![row("a", &["2s", "a", "main"])]);
        assert_eq!(
            said(&rows),
            [(
                "a".to_owned(),
                vec!["2s".to_owned(), "a".to_owned(), "main".to_owned()]
            )]
        );
        assert_eq!(
            rows.0.row_data(0).unwrap().cells,
            before,
            "the same model, changed"
        );

        rows.show(vec![row("c", &["1s"]), row("a", &["3s", "a"])]);
        assert_eq!(rows.0.row_count(), 2);
        assert_eq!(rows.0.row_data(0).unwrap().cells, before);
        assert_eq!(said(&rows)[1].1, ["3s", "a"]);

        rows.show(Vec::new());
        assert_eq!(rows.0.row_count(), 0);
    }
}
