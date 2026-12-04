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

type Loaded = Vec<(Option<MatchKey>, Arc<dyn Any + Send + Sync>)>;
type LoadFuture = Pin<Box<dyn Future<Output = laravel::Result<Loaded>> + Send>>;
/// Loads the intermediate models whose keys are the given values.
pub(crate) type IntermediateLoader = Arc<dyn Fn(Vec<Value<'static>>) -> LoadFuture + Send + Sync>;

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
    _parent: PhantomData<fn() -> P>,
}

impl<P, R> Clone for HasManyDeep<P, R> {
    fn clone(&self) -> Self {
        Self {
            spec: self.spec.clone(),
            query: self.query,
            loaders: self.loaders.clone(),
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
            _parent: PhantomData,
        }
    }

    pub(crate) fn from_spec(spec: Spec, query: Query<R>) -> Self {
        Self {
            spec,
            query,
            loaders: Vec::new(),
            _parent: PhantomData,
        }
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
    /// The model is read with one more query, by key, for all the related models at once.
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
            accessor: accessor.into(),
        });
        self.loaders.push(Arc::new(move |values| {
            load_intermediates(intermediate, values)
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
            _parent: PhantomData,
        }
    }

    /// This relation followed by `next`, from the related model on, as concatenating deep
    /// relations with `hasManyDeepFromRelations`. The related model's table becomes an
    /// intermediate table. Both relations' clauses apply; pivots and intermediate models don't.
    #[must_use]
    pub fn concat<S: Model>(&self, next: &HasManyDeep<R, S>) -> HasManyDeep<P, S> {
        HasManyDeep {
            spec: self.spec.concat(&next.spec),
            query: next.query,
            loaders: Vec::new(),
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
    ///
    /// # Errors
    ///
    /// Returns an error when the relation's keys don't fit its tables, or the parent lacks a
    /// local key column.
    pub fn query(&self, parent: &P) -> laravel::Result<Builder<R>> {
        let hop = self.spec.first_hop()?;
        let values = Spec::parent_values(parent, &hop)?;
        let mut query = self.spec.join((self.query)())?;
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

    /// [`load`](Self::load) with clauses for the related query, as
    /// `with(['comments' => fn ($query) => ...])`.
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

    /// [`load_deep`](Self::load_deep) with clauses for the related query.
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

    /// The relation's query of every parent, without the first hop's link to a parent.
    fn related(&self, condition: Option<Condition>) -> laravel::Result<(FirstHop, Builder<R>)> {
        let hop = self.spec.first_hop()?;
        let mut query = self.spec.join((self.query)())?;
        if let Some(condition) = condition {
            query = query.filter(condition);
        }
        Ok((hop, query))
    }

    fn existence(&self, condition: Option<Condition>) -> laravel::Result<Condition> {
        let (hop, query) = self.related(condition)?;
        if let ([through], [parent]) = (&hop.through[..], &hop.parent[..]) {
            let keys = query.select_column(col(through));
            return Ok(col(self.spec.parent.qualify(parent)).is_in(keys));
        }
        Ok(db::exists(query.filter(self.correlation(&hop))))
    }

    fn counting(&self, condition: Option<Condition>) -> laravel::Result<Expr> {
        let (hop, query) = self.related(condition)?;
        let query = query
            .filter(self.correlation(&hop))
            .select_column(col("*").count());
        Ok(db::expr(query))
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
        let (hop, query) = self.related(None)?;
        let query = clauses(query);

        let mut parent_keys = Vec::with_capacity(parents.len());
        let mut values: Vec<Vec<Value<'static>>> = Vec::new();
        let mut seen = HashSet::new();
        for parent in parents {
            let parent_values = Spec::parent_values(parent, &hop)?;
            let key: Option<Vec<MatchKey>> = parent_values.iter().map(match_key).collect();
            if let Some(key) = &key
                && seen.insert(key.clone())
            {
                values.push(parent_values);
            }
            parent_keys.push(key);
        }

        let selections = self.selections(&hop)?;
        let all_columns = col(format!("{}.*", self.spec.related.table));
        let mut rows: Vec<DeepRow<R>> = Vec::new();
        for chunk in values.chunks(CHUNK) {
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

        let deep = self.assemble(rows).await?;
        let mut dictionary: HashMap<Vec<MatchKey>, Vec<usize>> = HashMap::new();
        for (index, (key, _)) in deep.iter().enumerate() {
            if let Some(key) = key {
                dictionary.entry(key.clone()).or_default().push(index);
            }
        }
        Ok(parent_keys
            .iter()
            .map(|key| {
                key.as_ref()
                    .and_then(|key| dictionary.get(key))
                    .map_or_else(Vec::new, |indexes| {
                        indexes.iter().map(|&index| deep[index].1.clone()).collect()
                    })
            })
            .collect())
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
        for (index, intermediate) in self.spec.intermediates.iter().enumerate() {
            let table = self.spec.intermediate_table(intermediate.model)?;
            let key = table.key.as_deref().unwrap_or("id");
            selections.push(col(table.qualify(key)).alias(format!("{INTERMEDIATE}{index}")));
        }
        Ok(selections)
    }

    /// The related models of `rows` with their pivots and intermediate models, each with the
    /// parent key it matches.
    async fn assemble(
        &self,
        rows: Vec<DeepRow<R>>,
    ) -> laravel::Result<Vec<(Option<Vec<MatchKey>>, Deep<R>)>> {
        let mut intermediates: Vec<HashMap<MatchKey, Arc<dyn Any + Send + Sync>>> = Vec::new();
        for (index, loader) in self.loaders.iter().enumerate() {
            let alias = format!("{INTERMEDIATE}{index}");
            let mut keys: Vec<MatchKey> = rows
                .iter()
                .flat_map(|row| row.intermediates.iter())
                .filter(|(name, _)| *name == alias)
                .filter_map(|(_, key)| key.clone())
                .collect();
            keys.sort();
            keys.dedup();
            let mut models = HashMap::new();
            for chunk in keys.chunks(CHUNK) {
                let values: Vec<Value<'static>> = chunk
                    .iter()
                    .map(|key: &MatchKey| match key {
                        MatchKey::Integer(value) => Value::BigInteger(Some(*value)),
                        MatchKey::Text(value) => Value::Text(Some(value.clone().into())),
                    })
                    .collect();
                for (key, model) in loader(values).await? {
                    if let Some(key) = key {
                        models.insert(key, model);
                    }
                }
            }
            intermediates.push(models);
        }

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
                    {
                        let pivot = &self.spec.pivots[index];
                        pivots
                            .entry(pivot.accessor.clone())
                            .or_default()
                            .insert(pivot.columns[position].clone(), value);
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
                    if let Some(model) = key.and_then(|key| intermediates[index].get(&key)) {
                        found.insert(
                            self.spec.intermediates[index].accessor.clone(),
                            Arc::clone(model),
                        );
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

/// Loads the models `I` whose key is one of `values`, each with its key.
fn load_intermediates<I: Model>(query: Query<I>, values: Vec<Value<'static>>) -> LoadFuture {
    Box::pin(async move {
        let models: Vec<I> = query()
            .filter(I::META.key.expr().is_in(values))
            .get()
            .await?;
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
        Ok(self.many.get_deep(parent).await?.into_iter().next())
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

    /// [`load`](Self::load) with clauses for the related query.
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
