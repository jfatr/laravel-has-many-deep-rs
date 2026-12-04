//! The tables between a deep relation's far parent and its related model.

use laravel::model::Model;

/// The column that marks a soft-deleted row unless [`Through::soft_deletes_column`] names another,
/// as Laravel's `SoftDeletes`.
pub const DELETED_AT: &str = "deleted_at";

/// One table between a deep relation's far parent and its related model: a model's table, as
/// `User::class` in the PHP package's `$through` array, or a pivot table, as `'role_user'`.
///
/// ```
/// use laravel::model::model;
/// use laravel_has_many_deep::Through;
///
/// #[model]
/// pub struct User {
///     pub id: i64,
/// }
///
/// let users = Through::model::<User>();
/// let pivot = Through::table("role_user");
/// let aliased = Through::model::<User>().alias("authors"); // `User::class.' as authors'`
/// let renamed = Through::model::<User>().from("my_users"); // `User::class.' from my_users'`
/// let soft = Through::model::<User>().soft_deletes(); // `users.deleted_at is null`
/// # let _ = (users, pivot, aliased, renamed, soft);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Through {
    pub(crate) table: String,
    pub(crate) alias: Option<String>,
    /// The model's struct name, which `with_intermediate` finds the table by.
    pub(crate) model: Option<&'static str>,
    /// The model's key column.
    pub(crate) key: Option<String>,
    /// The column that other tables name the model by, `{model}_id`.
    pub(crate) foreign: Option<String>,
    /// The name that a polymorphic type column stores for the model.
    pub(crate) morph: Option<String>,
    /// The soft-delete column, unqualified.
    pub(crate) deleted_at: Option<String>,
    /// Whether the soft-delete filter is off, as `withTrashed`.
    pub(crate) trashed: bool,
    /// The connection the model declares (`#[model(connection)]`).
    pub(crate) connection: Option<&'static str>,
}

impl Through {
    /// The table of the model `M`, with its key, morph name and `{model}_id` foreign key.
    #[must_use]
    pub fn model<M: Model>() -> Self {
        Self {
            table: M::META.table.to_owned(),
            alias: None,
            model: Some(M::META.name),
            key: Some(M::META.key.name().to_owned()),
            foreign: Some(foreign_key_of(M::META.name)),
            morph: Some(M::META.morph.to_owned()),
            deleted_at: None,
            trashed: false,
            connection: M::META.connection,
        }
    }

    /// A table without a model, such as a pivot table.
    ///
    /// Its keys default to the next table's model, as a `Pivot` in the PHP package: see
    /// [`Key::Default`](crate::Key::Default).
    #[must_use]
    pub fn table(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            alias: None,
            model: None,
            key: None,
            foreign: None,
            morph: None,
            deleted_at: None,
            trashed: false,
            connection: None,
        }
    }

    /// Joins the table under `alias`, as `Model::class.' as alias'` in the PHP package, so that a
    /// relation can pass through the same table twice, or through its parent's or related model's
    /// table. Keys and soft-delete columns are qualified with the alias.
    #[must_use]
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Reads the model's rows from another table, as `Model::class.' from table'` in the PHP package.
    #[must_use]
    pub fn from(mut self, table: impl Into<String>) -> Self {
        self.table = table.into();
        self
    }

    /// Leaves out the table's soft-deleted rows, whose `deleted_at` isn't `NULL`, as a model with
    /// Laravel's `SoftDeletes` trait.
    #[must_use]
    pub fn soft_deletes(self) -> Self {
        self.soft_deletes_column(DELETED_AT)
    }

    /// Leaves out the table's soft-deleted rows, whose `column` isn't `NULL`.
    #[must_use]
    pub fn soft_deletes_column(mut self, column: impl Into<String>) -> Self {
        self.deleted_at = Some(column.into());
        self
    }

    /// The name the table's columns are qualified with: its alias, or else its name.
    pub(crate) fn qualifier(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.table)
    }

    /// The table as a join source, `table` or `table as alias`.
    pub(crate) fn source(&self) -> String {
        match &self.alias {
            Some(alias) => format!("{} as {alias}", self.table),
            None => self.table.clone(),
        }
    }

    /// `column` qualified with the table, unless it already is.
    pub(crate) fn qualify(&self, column: &str) -> String {
        if column.contains('.') {
            column.to_owned()
        } else {
            format!("{}.{column}", self.qualifier())
        }
    }

    /// The qualified soft-delete column, when the table filters its soft-deleted rows.
    pub(crate) fn deleted_at_column(&self) -> Option<String> {
        self.deleted_at
            .as_deref()
            .map(|column| self.qualify(column))
    }

    /// Whether the table is the one `name` names, by its name or its alias.
    pub(crate) fn is_named(&self, name: &str) -> bool {
        self.table == name || self.alias.as_deref() == Some(name)
    }
}

/// `{snake_case(name)}_id`, the foreign key that laravel-rust's `#[model]` gives relations to the
/// model `name`.
pub(crate) fn foreign_key_of(name: &str) -> String {
    format!("{}_id", snake_case(name))
}

/// `name` in snake case, as `#[model]` forms table names and foreign keys: `WorkStream` as
/// `work_stream`.
pub(crate) fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len() + 4);
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.extend(character.to_lowercase());
    }
    snake
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_case_matches_model_macro() {
        assert_eq!(snake_case("WorkStream"), "work_stream");
        assert_eq!(snake_case("User"), "user");
        assert_eq!(foreign_key_of("RoleUser"), "role_user_id");
    }

    #[test]
    fn qualifies_with_alias() {
        let table = Through::table("comments").alias("alias");
        assert_eq!(table.qualify("parent_id"), "alias.parent_id");
        assert_eq!(table.qualify("posts.id"), "posts.id");
        assert_eq!(table.source(), "comments as alias");
    }
}
