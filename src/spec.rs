//! A deep relation's tables and keys, and the clauses they add to a query.

use laravel::db::{self, Builder, Condition, Order, Value, col};
use laravel::model::Model;

use crate::key::Key;
use crate::row::column_value;
use crate::through::Through;

/// A clause that the relation's definition adds to every query, in order.
#[derive(Clone, Debug)]
pub(crate) enum Clause {
    Filter(Condition),
    Order(Order),
}

/// A pivot table's columns to read with each related model.
#[derive(Clone, Debug)]
pub(crate) struct PivotColumns {
    pub(crate) table: String,
    pub(crate) columns: Vec<String>,
    pub(crate) accessor: String,
}

/// An intermediate model to read with each related model.
#[derive(Clone, Debug)]
pub(crate) struct IntermediateModel {
    /// The model's struct name, which finds its table among the intermediate tables.
    pub(crate) model: &'static str,
    /// The table the model's own query reads.
    pub(crate) table: &'static str,
    pub(crate) accessor: String,
}

/// The parts of a deep relation that don't depend on its model types.
#[derive(Clone, Debug)]
pub(crate) struct Spec {
    pub(crate) parent: Through,
    pub(crate) through: Vec<Through>,
    pub(crate) related: Through,
    /// `foreign[i]` is on table `i + 1`.
    pub(crate) foreign: Vec<Key>,
    /// `local[i]` is on table `i`.
    pub(crate) local: Vec<Key>,
    pub(crate) clauses: Vec<Clause>,
    pub(crate) pivots: Vec<PivotColumns>,
    pub(crate) intermediates: Vec<IntermediateModel>,
}

/// The first hop, which links the far parent to the first table after it.
pub(crate) struct FirstHop {
    /// The qualified columns of the first table that hold the parent's key.
    pub(crate) through: Vec<String>,
    /// The parent's columns, unqualified, in the same order.
    pub(crate) parent: Vec<String>,
    /// The first table's morph type filter, for a polymorphic foreign key.
    pub(crate) morph: Option<Condition>,
}

impl Spec {
    pub(crate) fn new<P: Model, R: Model>(through: Vec<Through>) -> Self {
        let hops = through.len() + 1;
        let mut spec = Self {
            parent: Through::model::<P>(),
            through,
            related: Through::model::<R>(),
            foreign: vec![Key::Default; hops],
            local: vec![Key::Default; hops],
            clauses: Vec::new(),
            pivots: Vec::new(),
            intermediates: Vec::new(),
        };
        spec.resolve_defaults();
        spec
    }

    /// Table `index`: the parent at 0, the related model last.
    pub(crate) fn table(&self, index: usize) -> &Through {
        match index {
            0 => &self.parent,
            index if index <= self.through.len() => &self.through[index - 1],
            _ => &self.related,
        }
    }

    /// Replaces each [`Key::Default`] with the key the conventions give it, as the PHP package's
    /// `hasOneOrManyDeepForeignKeys` and `hasOneOrManyDeepLocalKeys`. A key the conventions can't
    /// give, a pivot table's next to another pivot table's, stays `Default` and fails the query.
    pub(crate) fn resolve_defaults(&mut self) {
        for index in 0..self.foreign.len() {
            let table = self.table(index);
            let next = self.table(index + 1);
            let (foreign, local) = if table.model.is_none() {
                (next.key.clone(), next.foreign.clone())
            } else {
                (table.foreign.clone(), table.key.clone())
            };
            if let (Key::Default, Some(column)) = (&self.foreign[index], foreign) {
                self.foreign[index] = Key::Column(column);
            }
            if let (Key::Default, Some(column)) = (&self.local[index], local) {
                self.local[index] = Key::Column(column);
            }
        }
    }

    /// The morph name of table `index`.
    fn morph(&self, index: usize) -> laravel::Result<&str> {
        let table = self.table(index);
        table.morph.as_deref().ok_or_else(|| {
            laravel::Error::msg(format!(
                "the deep relation's table `{}` has no model, so a polymorphic key can't name it",
                table.table
            ))
        })
    }

    /// The columns of `key`, a side of hop `hop`, or an error for a key the conventions couldn't
    /// give.
    fn unresolved(&self, hop: usize) -> laravel::Error {
        laravel::Error::msg(format!(
            "the deep relation can't tell the keys between `{}` and `{}`; pass them to `foreign_keys` and `local_keys`",
            self.table(hop).table,
            self.table(hop + 1).table
        ))
    }

    /// The error of a composite key of hop `hop` without columns, which would join on nothing.
    fn empty_composite(&self, hop: usize) -> laravel::Error {
        laravel::Error::msg(format!(
            "the composite keys between `{}` and `{}` have no columns",
            self.table(hop).table,
            self.table(hop + 1).table
        ))
    }

    /// The join condition of hop `hop` (from 1), and the filters of its polymorphic keys.
    fn join_condition(&self, hop: usize) -> laravel::Result<(Condition, Vec<Condition>)> {
        let table = self.table(hop);
        let next = self.table(hop + 1);
        let mut filters = Vec::new();
        let (local, foreign) = match (&self.local[hop], &self.foreign[hop]) {
            (Key::Default, _) | (_, Key::Default) => return Err(self.unresolved(hop)),
            (Key::Composite(local), Key::Composite(foreign)) => {
                if local.is_empty() {
                    return Err(self.empty_composite(hop));
                }
                if local.len() != foreign.len() {
                    return Err(laravel::Error::msg(format!(
                        "the composite keys between `{}` and `{}` have different numbers of columns",
                        table.table, next.table
                    )));
                }
                let pairs = local.iter().zip(foreign).map(|(local, foreign)| {
                    col(table.qualify(local)).eq(col(next.qualify(foreign)))
                });
                return Ok((db::all(pairs), filters));
            }
            (Key::Composite(_), _) | (_, Key::Composite(_)) => {
                return Err(laravel::Error::msg(format!(
                    "a composite key between `{}` and `{}` needs a composite key on the other side",
                    table.table, next.table
                )));
            }
            (local, foreign) => (local, foreign),
        };
        let local = match local {
            Key::Morph {
                type_column,
                id_column,
            } => {
                filters.push(col(table.qualify(type_column)).eq(self.morph(hop + 1)?.to_owned()));
                id_column
            }
            Key::Column(column) => column,
            Key::Default | Key::Composite(_) => unreachable!("matched above"),
        };
        let foreign = match foreign {
            Key::Morph {
                type_column,
                id_column,
            } => {
                filters.push(col(next.qualify(type_column)).eq(self.morph(hop)?.to_owned()));
                id_column
            }
            Key::Column(column) => column,
            Key::Default | Key::Composite(_) => unreachable!("matched above"),
        };
        Ok((
            col(table.qualify(local)).eq(col(next.qualify(foreign))),
            filters,
        ))
    }

    /// The first hop's columns.
    pub(crate) fn first_hop(&self) -> laravel::Result<FirstHop> {
        // The parent's table is the outer query's and the related model's is its query's, both
        // read under their own names: only intermediate tables can take an alias.
        for (role, table) in [("parent", &self.parent), ("related", &self.related)] {
            if let Some(alias) = &table.alias {
                return Err(laravel::Error::msg(format!(
                    "the deep relation's {role} table `{}` can't take the alias `{alias}`; only \
                     intermediate tables can",
                    table.table
                )));
            }
        }
        if self.foreign.is_empty() {
            return Err(laravel::Error::msg("the deep relation has no relations"));
        }
        let first = self.table(1);
        let mut morph = None;
        let through = match &self.foreign[0] {
            Key::Default => return Err(self.unresolved(0)),
            Key::Column(column) => vec![first.qualify(column)],
            Key::Morph {
                type_column,
                id_column,
            } => {
                morph = Some(col(first.qualify(type_column)).eq(self.morph(0)?.to_owned()));
                vec![first.qualify(id_column)]
            }
            Key::Composite(columns) => {
                if columns.is_empty() {
                    return Err(self.empty_composite(0));
                }
                columns.iter().map(|column| first.qualify(column)).collect()
            }
        };
        let parent = match &self.local[0] {
            Key::Default => return Err(self.unresolved(0)),
            Key::Column(column) => vec![column.clone()],
            Key::Composite(columns) => columns.clone(),
            Key::Morph { .. } => {
                return Err(laravel::Error::msg(
                    "a polymorphic local key on the far parent isn't supported, as in the PHP package",
                ));
            }
        };
        if through.len() != parent.len() {
            return Err(laravel::Error::msg(format!(
                "the far parent's key and `{}`'s have different numbers of columns",
                first.table
            )));
        }
        Ok(FirstHop {
            through,
            parent,
            morph,
        })
    }

    /// `query` with the joins of every hop after the first, their polymorphic filters, the
    /// soft-delete filters, and the definition's clauses.
    pub(crate) fn join<R>(&self, query: Builder<R>) -> laravel::Result<Builder<R>> {
        let mut query = self.join_tables(query)?;
        for clause in &self.clauses {
            query = match clause {
                Clause::Filter(condition) => query.filter(condition.clone()),
                Clause::Order(order) => query.order_by(order.clone()),
            };
        }
        Ok(query)
    }

    /// [`join`](Self::join) without the definition's clauses, which may name tables that only
    /// the related model's query function joins.
    pub(crate) fn join_tables<R>(&self, mut query: Builder<R>) -> laravel::Result<Builder<R>> {
        for hop in (1..=self.through.len()).rev() {
            let (condition, filters) = self.join_condition(hop)?;
            query = query.join(self.table(hop).source(), condition);
            for filter in filters {
                query = query.filter(filter);
            }
        }
        if let Some(morph) = self.first_hop()?.morph {
            query = query.filter(morph);
        }
        for table in self.through.iter().chain([&self.related]) {
            if let Some(column) = table.deleted_at_column().filter(|_| !table.trashed) {
                query = query.filter(col(column).is_null());
            }
        }
        Ok(query)
    }

    /// The values of the parent's key columns in `parent`.
    pub(crate) fn parent_values<P: Model>(
        parent: &P,
        hop: &FirstHop,
    ) -> laravel::Result<Vec<Value<'static>>> {
        hop.parent
            .iter()
            .map(|column| column_value(parent, column))
            .collect()
    }

    /// The intermediate table that holds the model `name`, as `with_intermediate` reads it.
    ///
    /// The model is read again with its own query, which reads its own table, so a table read
    /// `from` another one fails rather than load other rows.
    pub(crate) fn intermediate_table(
        &self,
        intermediate: &IntermediateModel,
    ) -> laravel::Result<&Through> {
        let name = intermediate.model;
        let table = self
            .through
            .iter()
            .find(|table| table.model == Some(name))
            .ok_or_else(|| {
                laravel::Error::msg(format!("the deep relation doesn't pass through `{name}`"))
            })?;
        if table.table != intermediate.table {
            return Err(laravel::Error::msg(format!(
                "the deep relation reads `{name}` from `{}`, but its query reads `{}`, so \
                 `with_intermediate` can't load it",
                table.table, intermediate.table
            )));
        }
        Ok(table)
    }

    /// The intermediate table named `name`, as `with_pivot` reads it.
    pub(crate) fn pivot_table(&self, name: &str) -> laravel::Result<&Through> {
        self.through
            .iter()
            .find(|table| table.is_named(name))
            .ok_or_else(|| {
                laravel::Error::msg(format!("the deep relation doesn't pass through `{name}`"))
            })
    }

    /// The spec in the other direction: the related model's table first, as the PHP package's
    /// `hasManyDeepFromReverse`.
    pub(crate) fn reverse(&self) -> Self {
        let mut through = self.through.clone();
        through.reverse();
        let mut foreign = self.local.clone();
        foreign.reverse();
        let mut local = self.foreign.clone();
        local.reverse();
        Self {
            parent: self.related.clone(),
            through,
            related: self.parent.clone(),
            foreign,
            local,
            clauses: Vec::new(),
            pivots: Vec::new(),
            intermediates: Vec::new(),
        }
    }

    /// This spec followed by `next`, whose parent is this spec's related model.
    pub(crate) fn concat(&self, next: &Self) -> Self {
        let mut through = self.through.clone();
        through.push(self.related.clone());
        through.extend(next.through.iter().cloned());
        let mut foreign = self.foreign.clone();
        foreign.extend(next.foreign.iter().cloned());
        let mut local = self.local.clone();
        local.extend(next.local.iter().cloned());
        let mut clauses = self.clauses.clone();
        clauses.extend(next.clauses.iter().cloned());
        Self {
            parent: self.parent.clone(),
            through,
            related: next.related.clone(),
            foreign,
            local,
            clauses,
            pivots: Vec::new(),
            intermediates: Vec::new(),
        }
    }
}
