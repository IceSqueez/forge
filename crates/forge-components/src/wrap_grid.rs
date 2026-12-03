use gpui::{AnyElement, Div, IntoElement, ParentElement, Rems, Styled, div, relative};

const ROUNDING_SLACK: f32 = 0.001;

pub fn wrap_grid(
    cells: Vec<AnyElement>,
    min_cell_width: Rems,
    max_columns: usize,
    gap: Rems,
) -> impl IntoElement {
    let columns = max_columns.max(1);
    let half_gap = Rems(gap.0 / 2.0);
    let column_share = relative((1.0 - ROUNDING_SLACK) / columns as f32);
    let slot = move || -> Div {
        div()
            .flex_basis(column_share)
            .flex_grow_1()
            .min_w(Rems(min_cell_width.0 + gap.0))
            .px(half_gap)
    };

    let mut lines = div().flex().flex_wrap().mx(-half_gap).mb(-gap).children(
        cells
            .into_iter()
            .map(|cell| slot().pb(gap).child(cell).into_any_element()),
    );
    for _ in 1..columns {
        lines = lines.child(slot());
    }

    div().w_full().child(lines)
}
