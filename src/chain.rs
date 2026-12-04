//! Deep relations built by concatenating relations, as the PHP package's
//! `hasManyDeepFromRelations`.

use std::fmt;
use std::marker::PhantomData;

use laravel::db::{IntoCondition, Order};
use laravel::model::Model;

use crate::deep::Connection;
use crate::key::Key;
use crate::spec::{Clause, Spec};
use crate::through::{Through, snake_case};
use crate::{HasManyDeep, HasOneDeep, Query};

/// A deep relation from `P`, built one relation at a time, that has reached the model `L`.
///
/// Each step names a relation of `L` the way laravel-rust's `#[model]` relation attributes name
/// it, with the same default keys, and an `_by` variant takes the keys a relation attribute sets
/// (`foreign_key`, `local_key`, ...). laravel-rust keeps the definitions of `#[model]` relations
/// private, so the steps restate them instead of taking `Post::comments`.
///
/// ```no_run
/// use laravel::model::model;
/// use laravel_has_many_deep::{FromRelations, HasManyDeep};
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
///     /// `hasManyDeepFromRelations($this->posts(), (new Post())->comments())`, where `posts` is a
///     /// has-many-through relation via users.
///     pub fn comments() -> HasManyDeep<Country, Comment> {
///         FromRelations::new(Country::query)
///             .has_many_through::<User, _>(Post::query)
///             .has_many(Comment::query)
///             .has_many_deep()
///     }
/// }
/// ```
pub struct FromRelations<P, L> {
    parent: Through,
    through: Vec<Through>,
    last: Through,
    foreign: Vec<Key>,
    local: Vec<Key>,
    clauses: Vec<Clause>,
    query: Query<L>,
    connection: Connection,
    _parent: PhantomData<fn() -> P>,
}

impl<P, L> fmt::Debug for FromRelations<P, L> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FromRelations")
            .field("parent", &self.parent.table)
            .field("through", &self.through)
            .field("last", &self.last.table)
            .field("foreign_keys", &self.foreign)
            .field("local_keys", &self.local)
            .finish_non_exhaustive()
    }
}

impl<M: Model> FromRelations<M, M> {
    /// Starts a deep relation from the model that `parent` queries, such as `Country::query`.
    #[must_use]
    pub fn new(parent: Query<M>) -> Self {
        Self {
            parent: Through::model::<M>(),
            through: Vec::new(),
            last: Through::model::<M>(),
            foreign: Vec::new(),
            local: Vec::new(),
            clauses: Vec::new(),
            query: parent,
            connection: Connection::Default,
            _parent: PhantomData,
        }
    }
}

impl<P: Model, L: Model> FromRelations<P, L> {
    /// Appends a relation from `L` to `N`, with its own intermediate tables and keys.
    fn step<N: Model>(
        mut self,
        related: Query<N>,
        through: impl IntoIterator<Item = Through>,
        foreign: impl IntoIterator<Item = Key>,
        local: impl IntoIterator<Item = Key>,
    ) -> FromRelations<P, N> {
        if !self.foreign.is_empty() {
            self.through.push(self.last);
        }
        self.through.extend(through);
        self.foreign.extend(foreign);
        self.local.extend(local);
        FromRelations {
            parent: self.parent,
            through: self.through,
            last: Through::model::<N>(),
            foreign: self.foreign,
            local: self.local,
            clauses: self.clauses,
            query: related,
            connection: self.connection,
            _parent: PhantomData,
        }
    }

    /// `L`'s key column.
    fn key(&self) -> Key {
        Key::from(self.last.key.clone())
    }

    /// `{l}_id`, the column other tables name `L` by.
    fn foreign_of_last(&self) -> Key {
        Key::from(self.last.foreign.clone())
    }

    /// A `#[has_many]` relation of `L`: `N`'s `{l}_id` holds `L`'s key.
    pub fn has_many<N: Model>(self, related: Query<N>) -> FromRelations<P, N> {
        let (foreign, local) = (self.foreign_of_last(), self.key());
        self.step(related, [], [foreign], [local])
    }

    /// A `#[has_many(foreign_key = .., local_key = ..)]` relation of `L`. The keys may be
    /// [composite](crate::CompositeKey).
    pub fn has_many_by<N: Model>(
        self,
        related: Query<N>,
        foreign_key: impl Into<Key>,
        local_key: impl Into<Key>,
    ) -> FromRelations<P, N> {
        self.step(related, [], [foreign_key.into()], [local_key.into()])
    }

    /// A `#[has_one]` relation of `L`, which joins as [`has_many`](Self::has_many).
    pub fn has_one<N: Model>(self, related: Query<N>) -> FromRelations<P, N> {
        self.has_many(related)
    }

    /// A `#[belongs_to]` relation of `L`: `L`'s `{n}_id` holds `N`'s key.
    pub fn belongs_to<N: Model>(self, related: Query<N>) -> FromRelations<P, N> {
        let target = Through::model::<N>();
        let (foreign, local) = (Key::from(target.key), Key::from(target.foreign));
        self.step(related, [], [foreign], [local])
    }

    /// A `#[belongs_to]` relation of `L` whose `foreign_key` column of `L` holds `owner_key` of
    /// `N`. The keys may be [composite](crate::CompositeKey).
    pub fn belongs_to_by<N: Model>(
        self,
        related: Query<N>,
        foreign_key: impl Into<Key>,
        owner_key: impl Into<Key>,
    ) -> FromRelations<P, N> {
        self.step(related, [], [owner_key.into()], [foreign_key.into()])
    }

    /// A `#[belongs_to_many]` relation of `L` through the join table `{l}_{n}` (the two snake
    /// case names in alphabetical order), with the columns `{l}_id` and `{n}_id`.
    pub fn belongs_to_many<N: Model>(self, related: Query<N>) -> FromRelations<P, N> {
        let mut names = [
            snake_case(self.last.model.unwrap_or_default()),
            snake_case(N::META.name),
        ];
        names.sort_unstable();
        let target = Through::model::<N>();
        let foreign = target.foreign.unwrap_or_default();
        let parent_column = self.last.foreign.clone().unwrap_or_default();
        self.belongs_to_many_by(related, &names.join("_"), &parent_column, &foreign)
    }

    /// A `#[belongs_to_many(table = .., foreign_join_key = .., related_join_key = ..)]` relation
    /// of `L`: the join table `table` links `L`'s key in `foreign_join_key` with `N`'s in
    /// `related_join_key`.
    pub fn belongs_to_many_by<N: Model>(
        self,
        related: Query<N>,
        table: &str,
        foreign_join_key: &str,
        related_join_key: &str,
    ) -> FromRelations<P, N> {
        let key = self.key();
        let related_key = Key::from(Through::model::<N>().key);
        self.step(
            related,
            [Through::table(table)],
            [Key::from(foreign_join_key), related_key],
            [key, Key::from(related_join_key)],
        )
    }

    /// A `#[morph_many]` relation of `L`: `N`'s `{name}_type` holds `L`'s morph name and
    /// `{name}_id` its key.
    pub fn morph_many<N: Model>(self, related: Query<N>, name: &str) -> FromRelations<P, N> {
        let key = self.key();
        self.step(related, [], [morph_key(name)], [key])
    }

    /// A `#[morph_one]` relation of `L`, which joins as [`morph_many`](Self::morph_many).
    pub fn morph_one<N: Model>(self, related: Query<N>, name: &str) -> FromRelations<P, N> {
        self.morph_many(related, name)
    }

    /// A `#[morph_to_many]` relation of `L` through the join table `table`, whose
    /// `{name}_type` and `{name}_id` hold `L`'s morph name and key, and whose `{n}_id` holds `N`'s
    /// key.
    pub fn morph_to_many<N: Model>(
        self,
        related: Query<N>,
        name: &str,
        table: &str,
    ) -> FromRelations<P, N> {
        let key = self.key();
        let target = Through::model::<N>();
        let (related_key, related_column) = (Key::from(target.key), Key::from(target.foreign));
        self.step(
            related,
            [Through::table(table)],
            [morph_key(name), related_key],
            [key, related_column],
        )
    }

    /// A `#[morphed_by_many]` relation of `L` through the join table `table`, whose `{l}_id`
    /// holds `L`'s key, and whose `{name}_type` and `{name}_id` hold `N`'s morph name and key.
    pub fn morphed_by_many<N: Model>(
        self,
        related: Query<N>,
        name: &str,
        table: &str,
    ) -> FromRelations<P, N> {
        let (key, column) = (self.key(), self.foreign_of_last());
        let related_key = Key::from(Through::model::<N>().key);
        self.step(
            related,
            [Through::table(table)],
            [column, related_key],
            [key, morph_key(name)],
        )
    }

    /// A `#[has_many_through]` (or `#[has_one_through]`) relation of `L` to `N` through `I`:
    /// `I`'s `{l}_id` holds `L`'s key and `N`'s `{i}_id` holds `I`'s key.
    pub fn has_many_through<I: Model, N: Model>(self, related: Query<N>) -> FromRelations<P, N> {
        let (key, column) = (self.key(), self.foreign_of_last());
        let intermediate = Through::model::<I>();
        let (intermediate_key, intermediate_column) = (
            Key::from(intermediate.key.clone()),
            Key::from(intermediate.foreign.clone()),
        );
        self.step(
            related,
            [intermediate],
            [column, intermediate_column],
            [key, intermediate_key],
        )
    }

    /// A deep relation of `L`, as concatenating a `HasManyDeep` in `hasManyDeepFromRelations`.
    /// Its clauses, soft deletes and connection come along; its pivots and intermediate models
    /// don't. A connection that differs from one an earlier relation named fails the queries:
    /// see [`HasManyDeep::connection`].
    #[must_use]
    pub fn deep<N: Model>(mut self, relation: &HasManyDeep<L, N>) -> FromRelations<P, N> {
        self.clauses.extend(relation.spec.clauses.iter().cloned());
        self.connection = self.connection.merge(relation.connection.clone());
        let spec = &relation.spec;
        let mut next = self.step(
            relation.query,
            spec.through.iter().cloned(),
            spec.foreign.iter().cloned(),
            spec.local.iter().cloned(),
        );
        next.last = spec.related.clone();
        next
    }

    /// Joins `L`'s table under `alias`, as a relation of an aliased model (`setAlias`) does in
    /// the PHP package. Only an intermediate model takes an alias: a later step must follow, or
    /// the relation's queries fail with an error naming the table.
    #[must_use]
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.last = self.last.alias(alias);
        self
    }

    /// Leaves out `L`'s soft-deleted rows, whose `deleted_at` isn't `NULL`.
    #[must_use]
    pub fn soft_deletes(mut self) -> Self {
        self.last = self.last.soft_deletes();
        self
    }

    /// Adds `condition` to the deep relation, as the constraints of the relations that
    /// `hasManyDeepFromRelationsWithConstraints` keeps. Qualify columns with their table.
    #[must_use]
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.clauses
            .extend(condition.into_condition().map(Clause::Filter));
        self
    }

    /// Orders the deep relation by `order`.
    #[must_use]
    pub fn order_by(mut self, order: impl Into<Order>) -> Self {
        self.clauses.push(Clause::Order(order.into()));
        self
    }

    /// The deep relation from `P` to `L`.
    #[must_use]
    pub fn has_many_deep(self) -> HasManyDeep<P, L> {
        let mut spec = Spec {
            parent: self.parent,
            through: self.through,
            related: self.last,
            foreign: self.foreign,
            local: self.local,
            clauses: self.clauses,
            pivots: Vec::new(),
            intermediates: Vec::new(),
        };
        spec.resolve_defaults();
        HasManyDeep::from_spec(spec, self.query, self.connection)
    }

    /// The deep relation from `P` to one `L`.
    #[must_use]
    pub fn has_one_deep(self) -> HasOneDeep<P, L> {
        self.has_many_deep().one()
    }
}

/// `{name}_type` and `{name}_id`.
fn morph_key(name: &str) -> Key {
    Key::morph(format!("{name}_type"), format!("{name}_id"))
}
