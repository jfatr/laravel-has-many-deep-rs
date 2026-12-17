//! `HasManyDeep` and `HasOneDeep`.

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;

use laravel::db::{self, Builder, Condition, Expr, IntoCondition, Order, Selection, Value, col};
use laravel::model::Model;

use crate::key::Key;
use crate::row::{
    DeepRow, INTERMEDIATE, MatchKey, PIVOT, Pivot, column_value, match_key, through_alias,
};
use crate::spec::{Clause, FirstHop, IntermediateModel, PivotColumns, Spec};
use crate::through::{DELETED_AT, Through, snake_case};
use crate::{Deep, Query};

/// The most parent keys one eager-loading query binds, as laravel-rust's own eager loads.
const CHUNK: usize = 1000;
/// The most parent keys one eager-loading query of a composite key binds: each key is an `or`
/// of `and` groups, and SQLite caps an expression's depth at 1000.
const COMPOSITE_CHUNK: usize = 100;

type Loaded = Vec<(Option<MatchKey>, Arc<dyn Any + Send + Sync>)>;
type LoadFuture = Pin<Box<dyn Future<Output = laravel::Result<Loaded>> + Send>>;
/// Loads the intermediate models whose keys the given subquery selects, on the given connection.
pub(crate) type IntermediateLoader =
    Arc<dyn Fn(Builder, Option<String>) -> LoadFuture + Send + Sync>;

/// The connection a deep relation's queries run on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Connection {
    /// The related model's own.
    #[default]
    Default,
    Named(String),
    /// Relations on two connections joined together, which no query can read.
    Conflict(String, String),
}

impl Connection {
    /// The connection of two relations joined together: the one that names one, and a conflict
    /// when both name different ones.
    pub(crate) fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Conflict(first, second), _) | (_, Self::Conflict(first, second)) => {
                Self::Conflict(first, second)
            }
            (Self::Default, other) => other,
            (this, Self::Default) => this,
            (Self::Named(first), Self::Named(second)) if first == second => Self::Named(first),
            (Self::Named(first), Self::Named(second)) => Self::Conflict(first, second),
        }
    }

    /// The named connection, or an error for a conflict.
    fn name(&self) -> laravel::Result<Option<&str>> {
        match self {
            Self::Default => Ok(None),
            Self::Named(name) => Ok(Some(name)),
            Self::Conflict(first, second) => Err(conflict(first, second)),
        }
    }
}

/// The error of a relation whose tables are on the connections `first` and `second`.
fn conflict(first: &str, second: &str) -> laravel::Error {
    laravel::Error::msg(format!(
        "the deep relation joins relations on the connections `{first}` and `{second}`"
    ))
}

/// A relation from a far parent `P` to related models `R` across any number of intermediate
/// tables, as the PHP package's `HasManyDeep`.
///
/// Define it as a function of the parent model, starting from the related model's query function
/// (where PHP names the related class) and the tables in between:
///
/// ```no_run
/// use laravel::model::model;
/// use laravel_has_many_deep::{HasManyDeep, Through};
///
/// #[model]
/// pub struct Country {
///     pub id: i64,
/// }
///
/// #[model]
/// pub struct User {
///     pub id: i64,
///     pub country_id: i64,
/// }
///
/// #[model]
/// pub struct Post {
///     pub id: i64,
///     pub user_id: i64,
/// }
///
/// #[model]
/// pub struct Comment {
///     pub id: i64,
///     pub post_id: i64,
/// }
///
/// impl Country {
///     /// Country → users → posts → comments.
///     pub fn comments() -> HasManyDeep<Country, Comment> {
///         HasManyDeep::new(Comment::query, [Through::model::<User>(), Through::model::<Post>()])
///     }
/// }
///
/// # async fn example() -> laravel::Result<()> {
/// let country = Country::find_or_fail(1).await?;
/// let comments = Country::comments().get(&country).await?;
///
/// let countries = Country::all().await?;
/// let per_country = Country::comments().load(&countries).await?;
///
/// let with_comments = Country::query().filter(Country::comments().exists()).get().await?;
/// # Ok(()) }
/// ```
pub struct HasManyDeep<P, R> {
    pub(crate) spec: Spec,
    pub(crate) query: Query<R>,
    pub(crate) loaders: Vec<IntermediateLoader>,
    /// The connection every query of the relation runs on.
    pub(crate) connection: Connection,
    _parent: PhantomData<fn() -> P>,
}

impl<P, R> Clone for HasManyDeep<P, R> {
    fn clone(&self) -> Self {
        Self {
            spec: self.spec.clone(),
            query: self.query,
            loaders: self.loaders.clone(),
            connection: self.connection.clone(),
            _parent: PhantomData,
        }
    }
}

impl<P, R> fmt::Debug for HasManyDeep<P, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HasManyDeep")
            .field("parent", &self.spec.parent.table)
            .field("through", &self.spec.through)
            .field("related", &self.spec.related.table)
            .field("foreign_keys", &self.spec.foreign)
            .field("local_keys", &self.spec.local)
            .field("connection", &self.connection)
            .finish_non_exhaustive()
    }
}

impl<P: Model, R: Model> HasManyDeep<P, R> {
    /// A relation to the models that `related` queries (such as `Comment::query`), through
    /// `through`, with the conventional keys, as `hasManyDeep(Comment::class, [User::class,
    /// Post::class])`.
    pub fn new(related: Query<R>, through: impl IntoIterator<Item = Through>) -> Self {
        Self {
            spec: Spec::new::<P, R>(through.into_iter().collect()),
            query: related,
            loaders: Vec::new(),
            connection: Connection::Default,
            _parent: PhantomData,
        }
    }

    pub(crate) fn from_spec(spec: Spec, query: Query<R>, connection: Connection) -> Self {
        Self {
            spec,
            query,
            loaders: Vec::new(),
            connection,
            _parent: PhantomData,
        }
    }

    /// Runs every query of the relation on the connection `name`, as the PHP relation inherits
    /// its parent's connection.
    ///
    /// laravel-rust 0.4 doesn't expose the connection a model was read from, so without this the
    /// relation runs on the connection its intermediate and related models declare with
    /// `#[model(connection)]`, else on the one the parent model declares, else on the default,
    /// whatever connection the parent came from. Its related rows, intermediate models and their
    /// subqueries all run on that one connection; models that declare different ones fail the
    /// relation's queries until this names one. A connection set in
    /// [`load_with`](Self::load_with)'s clauses reaches the related rows but not the intermediate
    /// models; set it here instead.
    ///
    /// Relations joined with [`concat`](Self::concat) or `FromRelations::deep` keep the connection
    /// that one of them names; when they name different ones, the relation's queries fail until
    /// this sets one.
    #[must_use]
    pub fn connection(mut self, name: impl Into<String>) -> Self {
        self.connection = Connection::Named(name.into());
        self
    }

    /// Sets the foreign keys, one per hop, as the PHP package's `$foreignKeys`: key `i` is on the
    /// table after hop `i`. A [`Key::Default`] (or `None`) keeps the conventional key.
    #[must_use]
    pub fn foreign_keys(mut self, keys: impl IntoIterator<Item: Into<Key>>) -> Self {
        override_keys(&mut self.spec.foreign, keys);
        self
    }

    /// Sets the local keys, one per hop, as the PHP package's `$localKeys`: key `i` is on the
    /// table before hop `i`, the far parent's for the first. A [`Key::Default`] (or `None`) keeps
    /// the conventional key.
    #[must_use]
    pub fn local_keys(mut self, keys: impl IntoIterator<Item: Into<Key>>) -> Self {
        override_keys(&mut self.spec.local, keys);
        self
    }

    /// Leaves out the related models whose `deleted_at` isn't `NULL`, as a related model with
    /// Laravel's `SoftDeletes` trait. Use [`Through::soft_deletes`] for an intermediate table.
    #[must_use]
    pub fn soft_deletes(self) -> Self {
        self.soft_deletes_column(DELETED_AT)
    }

    /// Leaves out the related models whose `column` isn't `NULL`.
    #[must_use]
    pub fn soft_deletes_column(mut self, column: impl Into<String>) -> Self {
        self.spec.related.deleted_at = Some(column.into());
        self
    }

    /// Includes the soft-deleted related models, as `withTrashed()`.
    #[must_use]
    pub fn with_trashed(mut self) -> Self {
        self.spec.related.trashed = true;
        self
    }

    /// Includes the soft-deleted rows of the tables whose soft-delete columns are `columns`,
    /// qualified, as `withTrashed(['users.deleted_at'])`.
    #[must_use]
    pub fn with_trashed_columns(mut self, columns: impl IntoIterator<Item: AsRef<str>>) -> Self {
        let columns: Vec<String> = columns
            .into_iter()
            .map(|column| column.as_ref().to_owned())
            .collect();
        for table in self.spec.through.iter_mut().chain([&mut self.spec.related]) {
            if table
                .deleted_at_column()
                .is_some_and(|column| columns.contains(&column))
            {
                table.trashed = true;
            }
        }
        self
    }

    /// Adds `condition` to every query of the relation, as a `where` in the PHP relation method.
    /// Qualify columns of the intermediate tables with their table, such as `col("posts.published")`.
    #[must_use]
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.spec
            .clauses
            .extend(condition.into_condition().map(Clause::Filter));
        self
    }

    /// Orders every query of the relation by `order`, such as `Comment::id.desc()`.
    #[must_use]
    pub fn order_by(mut self, order: impl Into<Order>) -> Self {
        self.spec.clauses.push(Clause::Order(order.into()));
        self
    }

    /// Reads `columns` of the intermediate table `table` (its name or alias) with each related
    /// model, under the accessor `table`, as `withPivot('role_user', ['role_id'])`. The deep
    /// results ([`get_deep`](Self::get_deep), [`load_deep`](Self::load_deep)) hold them.
    #[must_use]
    pub fn with_pivot(self, table: &str, columns: impl IntoIterator<Item: Into<String>>) -> Self {
        self.with_pivot_as(table, columns, table)
    }

    /// [`with_pivot`](Self::with_pivot) under another accessor. Calls with the same accessor add
    /// their columns together.
    #[must_use]
    pub fn with_pivot_as(
        mut self,
        table: &str,
        columns: impl IntoIterator<Item: Into<String>>,
        accessor: impl Into<String>,
    ) -> Self {
        let accessor = accessor.into();
        let columns = columns.into_iter().map(Into::into);
        if let Some(pivot) = self
            .spec
            .pivots
            .iter_mut()
            .find(|pivot| pivot.accessor == accessor)
        {
            pivot.columns.extend(columns);
        } else {
            self.spec.pivots.push(PivotColumns {
                table: table.to_owned(),
                columns: columns.collect(),
                accessor,
            });
        }
        self
    }

    /// Reads the intermediate model that `intermediate` queries (such as `Post::query`) with each
    /// related model, under its snake case name, as `withIntermediate(Post::class)`. The deep
    /// results ([`get_deep`](Self::get_deep), [`load_deep`](Self::load_deep)) hold them.
    ///
    /// The model is read with one more query for all the related models at once, by the keys a
    /// subquery of the relation selects, on the relation's [connection](Self::connection).
    #[must_use]
    pub fn with_intermediate<I: Model>(self, intermediate: Query<I>) -> Self {
        self.with_intermediate_as(intermediate, snake_case(I::META.name))
    }

    /// [`with_intermediate`](Self::with_intermediate) under another accessor.
    #[must_use]
    pub fn with_intermediate_as<I: Model>(
        mut self,
        intermediate: Query<I>,
        accessor: impl Into<String>,
    ) -> Self {
        self.spec.intermediates.push(IntermediateModel {
            model: I::META.name,
            table: I::META.table,
            accessor: accessor.into(),
        });
        self.loaders.push(Arc::new(move |keys, connection| {
            load_intermediates(intermediate, keys, connection)
        }));
        self
    }

    /// The relation from the related model back to the far parent, through the same tables in
    /// the other order, as `hasManyDeepFromReverse`. `parent` is the far parent's query function.
    ///
    /// The clauses, pivots and intermediate models stay with this relation.
    pub fn reverse(&self, parent: Query<P>) -> HasManyDeep<R, P> {
        HasManyDeep {
            spec: self.spec.reverse(),
            query: parent,
            loaders: Vec::new(),
            connection: self.connection.clone(),
            _parent: PhantomData,
        }
    }

    /// This relation followed by `next`, from the related model on, as concatenating deep
    /// relations with `hasManyDeepFromRelations`. The related model's table becomes an
    /// intermediate table. Both relations' clauses apply; pivots and intermediate models don't.
    /// The connection is the one either relation names: see [`connection`](Self::connection).
    #[must_use]
    pub fn concat<S: Model>(&self, next: &HasManyDeep<R, S>) -> HasManyDeep<P, S> {
        HasManyDeep {
            spec: self.spec.concat(&next.spec),
            query: next.query,
            loaders: Vec::new(),
            connection: self.connection.clone().merge(next.connection.clone()),
            _parent: PhantomData,
        }
    }

    /// The same relation returning at most one model per parent, as `one()`.
    #[must_use]
    pub fn one(self) -> HasOneDeep<P, R> {
        HasOneDeep { many: self }
    }

    /// The relation's query of `parent`'s related models, as `$country->comments()`.
    ///
    /// It's a query of the related model like any other, so it gets, paginates, counts, eager
    /// loads (`with`) and filters as usual. Filter the intermediate tables by qualified columns.
    /// It runs on the related model's connection unless [`connection`](Self::connection) names
    /// another.
    ///
    /// # Errors
    ///
    /// Returns an error when the relation's keys don't fit its tables, or the parent lacks a
    /// local key column.
    pub fn query(&self, parent: &P) -> laravel::Result<Builder<R>> {
        let hop = self.spec.first_hop()?;
        let values = Spec::parent_values(parent, &hop)?;
        let mut query = self.spec.join(self.start()?)?;
        if values.iter().any(|value| match_key(value).is_none()) {
            // A `NULL` key relates to nothing, as `where post_id = NULL`.
            return Ok(query.filter(col(&hop.through[0]).is_in(Vec::<Value<'static>>::new())));
        }
        for (column, value) in hop.through.iter().zip(values) {
            query = query.filter(col(column).eq(value));
        }
        Ok(query)
    }

    /// `parent`'s related models, as `$country->comments`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`query`](Self::query), and an error when the query fails or a row
    /// can't be read into the model.
    pub async fn get(&self, parent: &P) -> laravel::Result<Vec<R>> {
        self.query(parent)?.get().await
    }

    /// `parent`'s related models with their pivots and intermediate models.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_deep`](Self::load_deep).
    pub async fn get_deep(&self, parent: &P) -> laravel::Result<Vec<Deep<R>>> {
        let mut loaded = self
            .eager(std::slice::from_ref(parent), |query| query)
            .await?;
        Ok(loaded.pop().unwrap_or_default())
    }

    /// The related models of each of `parents`, in the parents' order, with one query per 1000
    /// parent keys, as eager loading `Country::with('comments')`.
    ///
    /// Load nested relations into each list with laravel-rust's `ModelList::load`.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_deep`](Self::load_deep).
    pub async fn load(&self, parents: &[P]) -> laravel::Result<Vec<Vec<R>>> {
        self.load_with(parents, |query| query).await
    }

    /// Load only matching rows, keeping a result slot for every parent, as in
    /// Laravel's filtered eager loads. The condition applies to this call only.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_with`](Self::load_with).
    pub async fn load_where(
        &self,
        parents: &[P],
        condition: impl IntoCondition,
    ) -> laravel::Result<Vec<Vec<R>>> {
        self.load_with(parents, |query| query.filter(condition))
            .await
    }

    /// [`load`](Self::load) with clauses for the related query, as
    /// `with(['comments' => fn ($query) => ...])`.
    ///
    /// The rows are read with their parents' keys beside them, so eager loads (`with`) set in
    /// `clauses` don't run: load nested relations on each list with laravel-rust's
    /// `ModelList::load`.
    ///
    /// `clauses` apply to each query of a batch of parents, 1000 per query for a single key and
    /// 100 for a composite key, so a `limit` in them limits each batch, not the whole load.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_deep`](Self::load_deep).
    pub async fn load_with(
        &self,
        parents: &[P],
        clauses: impl FnOnce(Builder<R>) -> Builder<R>,
    ) -> laravel::Result<Vec<Vec<R>>> {
        let loaded = self.eager(parents, clauses).await?;
        Ok(loaded
            .into_iter()
            .map(|models| models.into_iter().map(Deep::into_model).collect())
            .collect())
    }

    /// [`load`](Self::load) with the pivots and intermediate models of each related model.
    ///
    /// # Errors
    ///
    /// Returns an error when the relation's keys don't fit its tables, a parent lacks a local key
    /// column, a pivot or intermediate model isn't one of the relation's tables, a query fails, or
    /// a row can't be read.
    pub async fn load_deep(&self, parents: &[P]) -> laravel::Result<Vec<Vec<Deep<R>>>> {
        self.eager(parents, |query| query).await
    }

    /// [`load_deep`](Self::load_deep) with clauses for the related query. Eager loads (`with`) in
    /// `clauses` don't run, and the clauses apply per batch of parents, as in
    /// [`load_with`](Self::load_with).
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_deep`](Self::load_deep).
    pub async fn load_deep_with(
        &self,
        parents: &[P],
        clauses: impl FnOnce(Builder<R>) -> Builder<R>,
    ) -> laravel::Result<Vec<Vec<Deep<R>>>> {
        self.eager(parents, clauses).await
    }

    /// The condition that a parent has at least one related model, as `has('comments')`, for a
    /// query of the far parent.
    ///
    /// It compares the parent's key with the relation's keys in an uncorrelated subquery, so it
    /// works when the relation passes through the parent's own table. A composite key needs a
    /// correlated `exists` instead, which qualifies the parent's columns with its table name.
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables, a definition error that laravel-rust's
    /// own relation conditions also panic on.
    #[must_use]
    pub fn exists(&self) -> Condition {
        expect(self.existence(None))
    }

    /// The condition that a parent has at least one related model that meets `condition`, as
    /// `whereHas('comments', fn ($query) => ...)`.
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables.
    #[must_use]
    pub fn exists_where(&self, condition: impl IntoCondition) -> Condition {
        expect(self.existence(condition.into_condition()))
    }

    /// The number of a parent's related models, as a correlated subquery, as `withCount` reads it.
    /// Compare it, such as `Country::comments().count().ge(2)`, or order by it.
    ///
    /// The subquery names the far parent by its table, so a relation that passes through the
    /// parent's own table must join that table under an [alias](Through::alias), as the PHP
    /// package's `HasTableAlias`.
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables.
    #[must_use]
    pub fn count(&self) -> Expr {
        expect(self.counting(None))
    }

    /// The number of a parent's related models that meet `condition`, like [`count`](Self::count).
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables.
    #[must_use]
    pub fn count_where(&self, condition: impl IntoCondition) -> Expr {
        expect(self.counting(condition.into_condition()))
    }

    /// The related model's query, on the relation's connection.
    fn start(&self) -> laravel::Result<Builder<R>> {
        let query = (self.query)();
        Ok(match self.resolved_connection()? {
            Some(name) => query.connection(name),
            None => query,
        })
    }

    /// The one connection every query of the relation runs on: the one
    /// [`connection`](Self::connection) names; else the one the intermediate and related models
    /// declare (`#[model(connection)]`), which must agree; else the parent model's, as
    /// laravel-rust's own relations fall back to it; else none, the default.
    fn resolved_connection(&self) -> laravel::Result<Option<String>> {
        if let Some(name) = self.connection.name()? {
            return Ok(Some(name.to_owned()));
        }
        let mut declared: Option<&str> = None;
        for table in self.spec.through.iter().chain([&self.spec.related]) {
            match (declared, table.connection) {
                (Some(first), Some(second)) if first != second => {
                    return Err(conflict(first, second));
                }
                (None, Some(name)) => declared = Some(name),
                _ => {}
            }
        }
        Ok(declared.or(self.spec.parent.connection).map(str::to_owned))
    }

    /// The relation's query of every parent, without the first hop's link to a parent.
    ///
    /// `query` is the related model's query to start from: [`start`](Self::start) for a query the
    /// relation runs, the bare query function for a subquery, which runs on the outer query's
    /// connection.
    fn related(
        &self,
        query: Builder<R>,
        condition: Option<Condition>,
    ) -> laravel::Result<(FirstHop, Builder<R>)> {
        let hop = self.spec.first_hop()?;
        let mut query = self.spec.join(query)?;
        if let Some(condition) = condition {
            query = query.filter(condition);
        }
        Ok((hop, query))
    }

    fn existence(&self, condition: Option<Condition>) -> laravel::Result<Condition> {
        let (hop, query) = self.related((self.query)(), condition)?;
        let query = query.unordered();
        if let ([through], [parent]) = (&hop.through[..], &hop.parent[..]) {
            // No `NULL` on either side, so that the negation (`doesntHave`) is true for a parent
            // without related rows, as the PHP package's `not exists`.
            let keys = query
                .filter(col(through).is_not_null())
                .select_column(col(through));
            let parent = self.spec.parent.qualify(parent);
            return Ok(col(&parent).is_not_null() & col(&parent).is_in(keys));
        }
        self.correlatable()?;
        Ok(db::exists(query.filter(self.correlation(&hop))))
    }

    fn counting(&self, condition: Option<Condition>) -> laravel::Result<Expr> {
        let (hop, query) = self.related((self.query)(), condition)?;
        self.correlatable()?;
        let query = query
            .unordered()
            .filter(self.correlation(&hop))
            .select_column(col("*").count());
        Ok(db::expr(query))
    }

    /// An error when a table of the relation has the far parent's name, which would shadow the
    /// outer query's parent in a correlated subquery.
    fn correlatable(&self) -> laravel::Result<()> {
        let parent = self.spec.parent.qualifier();
        if let Some(table) = self
            .spec
            .through
            .iter()
            .chain([&self.spec.related])
            .find(|table| table.qualifier() == parent)
        {
            return Err(laravel::Error::msg(format!(
                "the deep relation joins `{}` without an alias, which a correlated subquery can't \
                 tell from its parent `{parent}`; alias the intermediate table",
                table.table
            )));
        }
        Ok(())
    }

    /// The first hop's columns equal to the outer query's parent columns.
    fn correlation(&self, hop: &FirstHop) -> Condition {
        db::all(
            hop.through
                .iter()
                .zip(&hop.parent)
                .map(|(through, parent)| col(through).eq(col(self.spec.parent.qualify(parent)))),
        )
    }

    /// The related models of each parent, as the PHP package's eager loading: one query of the
    /// related rows with the parent's key beside each, matched to the parents by that key.
    async fn eager(
        &self,
        parents: &[P],
        clauses: impl FnOnce(Builder<R>) -> Builder<R>,
    ) -> laravel::Result<Vec<Vec<Deep<R>>>> {
        let (hop, query) = self.related(self.start()?, None)?;
        let query = clauses(query);

        // Route each result directly to the first parent with this key. Only
        // repeated parents need a copy of the assembled models and pivots.
        let mut first = HashMap::with_capacity(parents.len());
        let mut duplicates = Vec::new();
        let mut values = Vec::new();
        for (index, parent) in parents.iter().enumerate() {
            let parent_values = Spec::parent_values(parent, &hop)?;
            let key: Option<Vec<MatchKey>> = parent_values.iter().map(match_key).collect();
            if let Some(key) = key {
                let owner = *first.entry(key).or_insert(index);
                if owner == index {
                    values.push(parent_values);
                } else {
                    duplicates.push((index, owner));
                }
            }
        }

        let selections = self.selections(&hop)?;
        let all_columns = col(format!("{}.*", self.spec.related.table));
        let mut rows: Vec<DeepRow<R>> = Vec::new();
        let size = if hop.through.len() == 1 {
            CHUNK
        } else {
            COMPOSITE_CHUNK
        };
        for chunk in values.chunks(size) {
            let condition = if let [through] = &hop.through[..] {
                col(through).is_in(
                    chunk
                        .iter()
                        .map(|values| values[0].clone())
                        .collect::<Vec<_>>(),
                )
            } else {
                db::any(chunk.iter().map(|values| {
                    db::all(
                        hop.through
                            .iter()
                            .zip(values)
                            .map(|(column, value)| col(column).eq(value.clone())),
                    )
                }))
            };
            let chunk_query = query
                .clone()
                .filter(condition)
                .select_column(all_columns.clone())
                .add_select(selections.clone());
            rows.extend(chunk_query.get::<DeepRow<R>>().await?);
        }

        // Which positions of the parents' key are ULIDs: the rows' keys are typed after them.
        let ulids: Vec<bool> = first
            .keys()
            .next()
            .map_or_else(Vec::new, |key: &Vec<MatchKey>| {
                key.iter()
                    .map(|key| matches!(key, MatchKey::Ulid(_)))
                    .collect()
            });
        let mut groups = vec![Vec::new(); parents.len()];
        for (key, model) in self.assemble(rows).await? {
            if let Some(owner) = key
                .map(|key| typed_like(key, &ulids))
                .and_then(|key| first.get(&key))
            {
                groups[*owner].push(model);
            }
        }
        for (index, owner) in duplicates {
            let (earlier, current) = groups.split_at_mut(index);
            current[0].clone_from(&earlier[owner]);
        }
        Ok(groups)
    }

    /// The columns an eager load reads beside the related model's: the parent's key, the pivot
    /// columns and the intermediate keys.
    fn selections(&self, hop: &FirstHop) -> laravel::Result<Vec<Selection>> {
        let mut selections: Vec<Selection> = hop
            .through
            .iter()
            .enumerate()
            .map(|(index, column)| col(column).alias(through_alias(index)))
            .collect();
        for (index, pivot) in self.spec.pivots.iter().enumerate() {
            let table = self.spec.pivot_table(&pivot.table)?;
            for (position, column) in pivot.columns.iter().enumerate() {
                selections
                    .push(col(table.qualify(column)).alias(format!("{PIVOT}{index}_{position}")));
            }
        }
        for (index, key) in self.intermediate_keys()?.into_iter().enumerate() {
            selections.push(col(key).alias(format!("{INTERMEDIATE}{index}")));
        }
        Ok(selections)
    }

    /// Per `with_intermediate` model, the subqueries of its keys, one per 1000 of them: the
    /// relation's tables joined from the related table, filtered by the key of one related row
    /// read per intermediate model, each related row at most once, so each model is read once, the database compares its key in
    /// its own type, and only the rows read count, whatever the query function or the clauses
    /// limit or order. The definition's clauses are left out: the rows read already met them.
    fn intermediate_subqueries(&self, rows: &[DeepRow<R>]) -> laravel::Result<Vec<Vec<Builder>>> {
        let related_key = R::META.key.name();
        let related_column = self.spec.related.qualify(related_key);
        let tables = self
            .spec
            .join_tables(db::table(self.spec.related.table.clone()))?
            .unordered();
        self.intermediate_keys()?
            .into_iter()
            .enumerate()
            .map(|(index, column)| {
                let alias = format!("{INTERMEDIATE}{index}");
                let mut seen = HashSet::new();
                let mut related = HashSet::new();
                let mut representatives: Vec<Value<'static>> = Vec::new();
                for row in rows {
                    let carried = row
                        .intermediates
                        .iter()
                        .find(|(name, _)| *name == alias)
                        .and_then(|(_, key)| key.clone());
                    if let Some(key) = carried
                        && seen.insert(key)
                    {
                        // A related row already read selects every intermediate model it joins.
                        let value = column_value(&row.model, related_key)?;
                        if match_key(&value).is_none_or(|key| related.insert(key)) {
                            representatives.push(value);
                        }
                    }
                }
                Ok(representatives
                    .chunks(CHUNK)
                    .map(|chunk| {
                        tables
                            .clone()
                            .filter(col(&related_column).is_in(chunk.to_vec()))
                            .select([col(&column)])
                    })
                    .collect())
            })
            .collect()
    }

    /// The qualified key column of each `with_intermediate` model.
    fn intermediate_keys(&self) -> laravel::Result<Vec<String>> {
        self.spec
            .intermediates
            .iter()
            .map(|intermediate| {
                let table = self.spec.intermediate_table(intermediate)?;
                Ok(table.qualify(table.key.as_deref().unwrap_or("id")))
            })
            .collect()
    }

    /// The related models of `rows` with their pivots and intermediate models, each with the
    /// parent key it matches.
    async fn assemble(
        &self,
        rows: Vec<DeepRow<R>>,
    ) -> laravel::Result<Vec<(Option<Vec<MatchKey>>, Deep<R>)>> {
        let mut intermediates: Vec<HashMap<MatchKey, Arc<dyn Any + Send + Sync>>> =
            vec![HashMap::new(); self.loaders.len()];
        if !self.loaders.is_empty() {
            let connection = self.resolved_connection()?;
            for ((loader, models), subqueries) in self
                .loaders
                .iter()
                .zip(&mut intermediates)
                .zip(self.intermediate_subqueries(&rows)?)
            {
                for keys in subqueries {
                    for (key, model) in loader(keys, connection.clone()).await? {
                        if let Some(key) = key {
                            models.insert(key, model);
                        }
                    }
                }
            }
        }

        // Whether each intermediate model is keyed by a ULID: its rows' keys are typed after it.
        let ulid_keys: Vec<bool> = intermediates
            .iter()
            .map(|models| models.keys().any(|key| matches!(key, MatchKey::Ulid(_))))
            .collect();
        Ok(rows
            .into_iter()
            .map(|row| {
                let key: Option<Vec<MatchKey>> = row.through.into_iter().collect();
                let mut pivots: BTreeMap<String, Pivot> = BTreeMap::new();
                for (alias, value) in row.pivots {
                    if let Some((index, position)) = alias
                        .strip_prefix(PIVOT)
                        .and_then(|rest| rest.split_once('_'))
                        .and_then(|(index, position)| {
                            Some((
                                index.parse::<usize>().ok()?,
                                position.parse::<usize>().ok()?,
                            ))
                        })
                        && let Some(pivot) = self.spec.pivots.get(index)
                        && let Some(column) = pivot.columns.get(position)
                    {
                        // A column of the related model that only looks like an alias of ours
                        // maps to no pivot column and is skipped.
                        pivots
                            .entry(pivot.accessor.clone())
                            .or_default()
                            .insert(column.clone(), value);
                    }
                }
                let mut found = BTreeMap::new();
                for (alias, key) in row.intermediates {
                    let Some(index) = alias
                        .strip_prefix(INTERMEDIATE)
                        .and_then(|index| index.parse::<usize>().ok())
                    else {
                        continue;
                    };
                    if let (Some(models), Some(intermediate)) =
                        (intermediates.get(index), self.spec.intermediates.get(index))
                        && let Some(model) = key
                            .map(|key| {
                                if ulid_keys.get(index) == Some(&true) {
                                    key.into_ulid()
                                } else {
                                    key
                                }
                            })
                            .and_then(|key| models.get(&key))
                    {
                        found.insert(intermediate.accessor.clone(), Arc::clone(model));
                    }
                }
                (
                    key,
                    Deep {
                        model: row.model,
                        pivots,
                        intermediates: found,
                    },
                )
            })
            .collect())
    }
}

/// `key`, read from a row, with each position where the parents' key is a ULID typed as one.
fn typed_like(key: Vec<MatchKey>, ulids: &[bool]) -> Vec<MatchKey> {
    key.into_iter()
        .zip(ulids.iter().chain(std::iter::repeat(&false)))
        .map(|(key, ulid)| if *ulid { key.into_ulid() } else { key })
        .collect()
}

/// Sets each key of `keys` that isn't [`Key::Default`] at its position in `target`.
fn override_keys(target: &mut [Key], keys: impl IntoIterator<Item: Into<Key>>) {
    for (slot, key) in target.iter_mut().zip(keys) {
        let key = key.into();
        if key != Key::Default {
            *slot = key;
        }
    }
}

/// The value of a definition that can't fail once the relation's keys fit its tables.
fn expect<T>(result: laravel::Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("invalid deep relation: {error}"))
}

/// Loads the models `I` whose key `keys` selects, on `connection` when given, each with its key.
fn load_intermediates<I: Model>(
    query: Query<I>,
    keys: Builder,
    connection: Option<String>,
) -> LoadFuture {
    Box::pin(async move {
        let mut query = query();
        if let Some(name) = connection {
            query = query.connection(name);
        }
        let models: Vec<I> = query.filter(I::META.key.expr().is_in(keys)).get().await?;
        models
            .into_iter()
            .map(|model| {
                let key = match_key(&column_value(&model, I::META.key.name())?);
                Ok((key, Arc::new(model) as Arc<dyn Any + Send + Sync>))
            })
            .collect()
    })
}

/// A relation from a far parent `P` to at most one related model `R` across any number of
/// intermediate tables, as the PHP package's `HasOneDeep`: the first row of the `HasManyDeep`
/// query, in its order.
pub struct HasOneDeep<P, R> {
    pub(crate) many: HasManyDeep<P, R>,
}

impl<P, R> Clone for HasOneDeep<P, R> {
    fn clone(&self) -> Self {
        Self {
            many: self.many.clone(),
        }
    }
}

impl<P, R> fmt::Debug for HasOneDeep<P, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("HasOneDeep")
            .field(&self.many)
            .finish()
    }
}

impl<P: Model, R: Model> HasOneDeep<P, R> {
    /// A relation to one model of those that `related` queries, through `through`, with the
    /// conventional keys, as `hasOneDeep(Comment::class, [User::class, Post::class])`.
    pub fn new(related: Query<R>, through: impl IntoIterator<Item = Through>) -> Self {
        HasManyDeep::new(related, through).one()
    }

    /// Applies `change` to the underlying [`HasManyDeep`], for its builder methods (keys, soft
    /// deletes, clauses, pivots, intermediate models).
    #[must_use]
    pub fn map(self, change: impl FnOnce(HasManyDeep<P, R>) -> HasManyDeep<P, R>) -> Self {
        Self {
            many: change(self.many),
        }
    }

    /// Runs every query of the relation on the connection `name`: see
    /// [`HasManyDeep::connection`].
    #[must_use]
    pub fn connection(self, name: impl Into<String>) -> Self {
        self.map(|many| many.connection(name))
    }

    /// The same relation returning every related model.
    #[must_use]
    pub fn many(self) -> HasManyDeep<P, R> {
        self.many
    }

    /// The relation from the related model back to the far parent: see [`HasManyDeep::reverse`].
    pub fn reverse(&self, parent: Query<P>) -> HasManyDeep<R, P> {
        self.many.reverse(parent)
    }

    /// The relation's query of `parent`'s related models, limited to one row.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::query`].
    pub fn query(&self, parent: &P) -> laravel::Result<Builder<R>> {
        Ok(self.many.query(parent)?.limit(1))
    }

    /// `parent`'s related model, or `None`, as `$country->comment` (where PHP's `withDefault`
    /// would build an empty model, use `unwrap_or_else`).
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::get`].
    pub async fn get(&self, parent: &P) -> laravel::Result<Option<R>> {
        self.many.query(parent)?.first().await
    }

    /// `parent`'s related model with its pivots and intermediate models.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::load_deep`].
    pub async fn get_deep(&self, parent: &P) -> laravel::Result<Option<Deep<R>>> {
        let mut loaded = self
            .many
            .eager(std::slice::from_ref(parent), |query| query.limit(1))
            .await?;
        Ok(loaded.pop().and_then(|models| models.into_iter().next()))
    }

    /// The related model of each of `parents`, in the parents' order: the first of each parent's
    /// related rows, as eager loading `Country::with('comment')`.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::load_deep`].
    pub async fn load(&self, parents: &[P]) -> laravel::Result<Vec<Option<R>>> {
        self.load_with(parents, |query| query).await
    }

    /// Load only matching rows, keeping a result slot for every parent, as in
    /// Laravel's filtered eager loads. The condition applies to this call only.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`load_with`](Self::load_with).
    pub async fn load_where(
        &self,
        parents: &[P],
        condition: impl IntoCondition,
    ) -> laravel::Result<Vec<Option<R>>> {
        self.load_with(parents, |query| query.filter(condition))
            .await
    }

    /// [`load`](Self::load) with clauses for the related query, which apply per batch of parents
    /// as in [`HasManyDeep::load_with`].
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::load_deep`].
    pub async fn load_with(
        &self,
        parents: &[P],
        clauses: impl FnOnce(Builder<R>) -> Builder<R>,
    ) -> laravel::Result<Vec<Option<R>>> {
        let loaded = self.many.load_with(parents, clauses).await?;
        Ok(loaded
            .into_iter()
            .map(|models| models.into_iter().next())
            .collect())
    }

    /// [`load`](Self::load) with the pivots and intermediate models of each related model.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HasManyDeep::load_deep`].
    pub async fn load_deep(&self, parents: &[P]) -> laravel::Result<Vec<Option<Deep<R>>>> {
        let loaded = self.many.load_deep(parents).await?;
        Ok(loaded
            .into_iter()
            .map(|models| models.into_iter().next())
            .collect())
    }

    /// The condition that a parent has a related model: see [`HasManyDeep::exists`].
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables.
    #[must_use]
    pub fn exists(&self) -> Condition {
        self.many.exists()
    }

    /// The condition that a parent has a related model that meets `condition`.
    ///
    /// # Panics
    ///
    /// Panics when the relation's keys don't fit its tables.
    #[must_use]
    pub fn exists_where(&self, condition: impl IntoCondition) -> Condition {
        self.many.exists_where(condition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_keys_are_typed_position_by_position() {
        let upper = || MatchKey::Text("01JFK3Z8N4C5V6B7M8Q9R0S1T2".into());
        let ulid = || MatchKey::Ulid("01jfk3z8n4c5v6b7m8q9r0s1t2".into());
        assert_eq!(
            typed_like(vec![upper(), upper()], &[true, false]),
            [ulid(), upper()]
        );
        assert_eq!(
            typed_like(vec![upper(), upper()], &[false, true]),
            [upper(), ulid()]
        );
        assert_eq!(typed_like(vec![upper(), upper()], &[]), [upper(), upper()]);
    }
}
