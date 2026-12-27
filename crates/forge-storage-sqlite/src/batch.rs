use sqlx::{QueryBuilder, Sqlite, SqliteConnection};

use crate::error::SqliteStorageError;

const MAX_BOUND_PARAMETERS: usize = 32_766;
const MAX_ROWS_PER_STATEMENT: usize = 256;

pub(crate) fn rows_per_statement(columns: usize) -> usize {
    (MAX_BOUND_PARAMETERS / columns.max(1)).clamp(1, MAX_ROWS_PER_STATEMENT)
}

pub(crate) async fn insert_rows<T>(
    conn: &mut SqliteConnection,
    head: &str,
    columns: usize,
    tail: &str,
    rows: &[T],
    mut bind_row: impl FnMut(&mut sqlx::query_builder::Separated<'_, Sqlite, &'static str>, &T),
) -> Result<(), SqliteStorageError> {
    for chunk in rows.chunks(rows_per_statement(columns)) {
        let mut builder = QueryBuilder::<Sqlite>::new(head);
        builder.push_values(chunk, |mut separated, row| bind_row(&mut separated, row));
        builder.push(tail);
        builder
            .build()
            .execute(&mut *conn)
            .await
            .map_err(SqliteStorageError::Sqlx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    mod rows_per_statement {
        use super::*;

        #[test]
        fn stays_within_bound_parameter_ceiling() {
            for columns in 1..=MAX_BOUND_PARAMETERS {
                let rows = rows_per_statement(columns);
                assert!(
                    (1..=MAX_ROWS_PER_STATEMENT).contains(&rows)
                        && rows * columns <= MAX_BOUND_PARAMETERS,
                    "{columns} columns -> {rows} rows"
                );
            }
        }
    }
}
