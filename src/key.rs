//! The keys that link two neighbouring tables of a deep relation.

/// The column, or columns, that one side of a hop of a deep relation joins on.
///
/// A deep relation over `n` intermediate tables has `n + 1` hops. Hop `i` joins table `i` (the
/// far parent is table 0) by its *local* key to table `i + 1` (the related model is the last
/// table) by its *foreign* key, as the PHP package's `$localKeys[$i]` and `$foreignKeys[$i]`.
///
/// Most keys convert from a plain column name:
///
/// ```
/// use laravel_has_many_deep::{CompositeKey, Key};
///
/// let column: Key = "user_id".into();
/// let qualified: Key = "users.team_id".into();
/// let morph: Key = ("likeable_type", "likeable_id").into();
/// let composite: Key = CompositeKey::new(["team_id", "work_stream_id"]).into();
/// let default = Key::Default;
/// # let _ = (column, qualified, morph, composite, default);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Key {
    /// The key that the framework's conventions give this side of the hop, as `null` does in the
    /// PHP package's key arrays.
    ///
    /// A foreign key defaults to `{model}_id`, the snake case name of the table's model before it
    /// with `_id`, and a local key to the model's key column. On a pivot table, which has no model,
    /// the foreign key defaults to the next model's key column and the local key to the next
    /// model's `{model}_id`.
    #[default]
    Default,
    /// One column, such as `user_id`. A name with a `.` is already qualified with its table, such
    /// as `users.team_id`; any other name is qualified with the hop's table.
    Column(String),
    /// A polymorphic key: a type column, which must hold the morph name of the model on the other
    /// side of the hop, and an id column, such as `("likeable_type", "likeable_id")`.
    Morph {
        /// The column that holds the other model's morph name, such as `likeable_type`.
        type_column: String,
        /// The column that holds the other model's key, such as `likeable_id`.
        id_column: String,
    },
    /// Several columns that match column by column, such as `team_id` and `work_stream_id`. Both
    /// sides of a hop with a composite key must be composite, with as many columns.
    Composite(Vec<String>),
}

impl Key {
    /// A polymorphic key from its type and id columns, such as
    /// `Key::morph("likeable_type", "likeable_id")`.
    pub fn morph(type_column: impl Into<String>, id_column: impl Into<String>) -> Self {
        Self::Morph {
            type_column: type_column.into(),
            id_column: id_column.into(),
        }
    }
}

impl From<&str> for Key {
    fn from(column: &str) -> Self {
        Self::Column(column.to_owned())
    }
}

impl From<String> for Key {
    fn from(column: String) -> Self {
        Self::Column(column)
    }
}

impl<T: Into<Key>> From<Option<T>> for Key {
    /// `None` is [`Key::Default`], as `null` in the PHP package's key arrays.
    fn from(key: Option<T>) -> Self {
        key.map_or(Self::Default, Into::into)
    }
}

impl From<(&str, &str)> for Key {
    /// A `(type, id)` pair is a [`Key::Morph`], as `['likeable_type', 'likeable_id']` in PHP.
    fn from((type_column, id_column): (&str, &str)) -> Self {
        Self::morph(type_column, id_column)
    }
}

impl From<CompositeKey> for Key {
    fn from(key: CompositeKey) -> Self {
        Self::Composite(key.columns)
    }
}

/// Several columns that make up one key, as the PHP package's `CompositeKey`.
///
/// ```
/// use laravel_has_many_deep::CompositeKey;
///
/// let key = CompositeKey::new(["team_id", "work_stream_id"]);
/// assert_eq!(key.columns, ["team_id", "work_stream_id"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositeKey {
    /// The key's columns, in the order they match the other side's.
    pub columns: Vec<String>,
}

impl CompositeKey {
    /// A key of `columns`.
    pub fn new(columns: impl IntoIterator<Item: Into<String>>) -> Self {
        Self {
            columns: columns.into_iter().map(Into::into).collect(),
        }
    }
}
