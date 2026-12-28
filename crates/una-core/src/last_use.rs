//! An index of where Core IR reads and binds each name, which answers whether an expression
//! reads a binding without a set of names per expression (#3507): the interpreter asks it at
//! each binding that could give its value up (#30, #201, #3065).
//!
//! **The index.** One pass over a body numbers its expressions, its reads and its binders in the
//! order it meets them. What is inside an expression is then what lies between the numbers at
//! its start and at its end, and "does `rest` read `x`" is "has `x` a read between the two".
//!
//! **Names, not bindings.** The answer is by name: a read of an inner binding named `x` counts as
//! a read of every `x` around it, in whichever branch, loop or lambda it stands, and a name that
//! two branches bind is one name. The binders of values are unique in a declaration, so this is
//! exact there. [`NameUses::bound_in`] depends on it: a loop that binds a name anew must bind
//! the very binding that its body reads.
//!
//! **Values, not capabilities.** Only the names of values count. The name that a `with` gives a
//! capability is one the program chose, and may be that of a value around it.
//!
//! **Captures.** A read `a.f` in code that runs in place reads that field alone. In a lambda, a
//! `checked` predicate or a task, the capture holds all of `a`, so seen from outside of it the
//! read is of `a` whole; seen from inside, where that code runs in place, it is of the field. Each
//! field read is kept once, with the capture it stands in, whatever the nesting.
//!
//! **Costs.** For a body of n expressions, reads and binders: O(n) expected time to add, with no
//! recursion, and O(n) space, however deep its lambdas nest. A question takes O(1) expected for
//! its lookups and O(log r) for the r reads of the name.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::{Atom, Bound, Expr, LoopSource, OnStop, Rhs, Source};

/// The memory that the index needs next does not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoRoom;

/// Whether the holder of the index may allocate this many bytes more.
type Room<'r> = &'r dyn Fn(usize) -> bool;

/// The numbers from `start` to before `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    start: u32,
    end: u32,
}

/// Where the bodies added to it read and bind each name.
#[derive(Debug, Default)]
pub struct LastUse<'e> {
    /// The next number.
    next: u32,
    /// The stretch of each expression, by its address: the bodies outlive the index.
    places: HashMap<*const Expr, Stretch, BuildHasherDefault<Address>>,
    /// The uses of each name.
    names: HashMap<&'e str, Uses>,
    /// The reads of each field of each name, by its position, in increasing order.
    fields: HashMap<(&'e str, usize), Vec<u32>>,
}

/// The uses of one name, each list in increasing order.
#[derive(Debug, Default)]
struct Uses {
    /// The reads of the whole value.
    whole: Vec<u32>,
    /// The binders.
    bound: Vec<u32>,
    /// The field reads, for a name that has some.
    fields: Option<Box<Fields>>,
}

/// The field reads of one name, whatever the field.
#[derive(Debug, Default)]
struct Fields {
    /// Each read, with the number at the start of the innermost capture it stands in, or of
    /// its body when it stands in none.
    all: Vec<(u32, u32)>,
    /// The reads of `all` that stand in another capture than the read before them.
    turns: Vec<u32>,
}

/// Hashes an address by one multiplication, which spreads its low bits, all equal by alignment,
/// over the word. The keys are the addresses of a program's expressions, which no input chooses.
#[derive(Debug, Default)]
struct Address(u64);

impl Hasher for Address {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_usize(usize::from(*byte));
        }
    }

    fn write_usize(&mut self, n: usize) {
        let mixed = (self.0 ^ n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

/// Whether `list`, in increasing order, has a number of `stretch`. O(log(length)).
fn meets(list: &[u32], stretch: Stretch) -> bool {
    list.get(list.partition_point(|&at| at < stretch.start))
        .is_some_and(|&at| at < stretch.end)
}

impl Fields {
    /// Whether a capture inside `stretch` makes one of the reads, which is then of the whole
    /// value for the code of `stretch`.
    fn captured(&self, stretch: Stretch) -> bool {
        let first = self.all.partition_point(|&(at, _)| at < stretch.start);
        let Some(&(at, capture)) = self.all.get(first).filter(|(at, _)| *at < stretch.end) else {
            return false;
        };
        // A capture inside the stretch starts after it does; the one around it, at its start or
        // before. When the first read stands in the latter, one of the former shows as a turn.
        capture > stretch.start
            || meets(
                &self.turns,
                Stretch {
                    start: at.saturating_add(1),
                    end: stretch.end,
                },
            )
    }
}

impl<'e> LastUse<'e> {
    /// Whether `body` was added, by itself or inside another. O(1).
    #[must_use]
    pub fn has(&self, body: &Expr) -> bool {
        self.places.contains_key(&std::ptr::from_ref(body))
    }

    /// Adds `body` and every expression in it, the bodies of its lambdas, predicates and tasks
    /// included. Asks `room` before each allocation for the bytes it takes, those of the storage
    /// it replaces included.
    ///
    /// # Errors
    ///
    /// [`NoRoom`] when `room` or the allocator refuses. The index then lacks `body`, and still
    /// answers for what it had.
    pub fn add(&mut self, body: &'e Expr, room: &dyn Fn(usize) -> bool) -> Result<(), NoRoom> {
        let capture = self.next;
        let mut pass = Pass {
            index: self,
            steps: Vec::new(),
            capture,
            room,
        };
        pass.step(Step::Enter(body))?;
        while let Some(step) = pass.steps.pop() {
            pass.run(step)?;
        }
        Ok(())
    }

    /// The uses of `name`, to ask about.
    #[must_use]
    pub fn of<'i>(&'i self, name: &'i str) -> NameUses<'i> {
        NameUses {
            index: self,
            name,
            uses: self.names.get(name),
        }
    }

    /// From the start of `from` to the end of `to`, an expression in it, or `from` itself.
    /// `None` when the index lacks one of them.
    #[must_use]
    pub fn stretch(&self, from: &Expr, to: &Expr) -> Option<Stretch> {
        let start = self.places.get(&std::ptr::from_ref(from))?.start;
        let end = self.places.get(&std::ptr::from_ref(to))?.end;
        Some(Stretch { start, end })
    }

    /// How many numbers the index keeps: its size, for the tests of its growth.
    #[must_use]
    pub fn size(&self) -> usize {
        let uses = self.names.values().map(|uses| {
            let fields = uses
                .fields
                .as_ref()
                .map_or(0, |fields| 2 * fields.all.len() + fields.turns.len());
            uses.whole.len() + uses.bound.len() + fields
        });
        let fields = self.fields.values().map(Vec::len);
        2 * self.places.len() + uses.sum::<usize>() + fields.sum::<usize>()
    }
}

/// The uses of one name in a [`LastUse`].
#[derive(Clone, Copy, Debug)]
pub struct NameUses<'i> {
    index: &'i LastUse<'i>,
    name: &'i str,
    uses: Option<&'i Uses>,
}

impl NameUses<'_> {
    /// Whether `expr` reads the name, whole or by a field, in it and in the lambdas, predicates
    /// and tasks it makes. `true` for an expression the index lacks.
    #[must_use]
    pub fn read_in(self, expr: &Expr) -> bool {
        let Some(&place) = self.index.places.get(&std::ptr::from_ref(expr)) else {
            return true;
        };
        self.uses.is_some_and(|uses| {
            meets(&uses.whole, place)
                || uses.fields.as_ref().is_some_and(|fields| {
                    let first = fields.all.partition_point(|&(at, _)| at < place.start);
                    fields.all.get(first).is_some_and(|&(at, _)| at < place.end)
                })
        })
    }

    /// Whether `expr` reads the name whole, or its field at `index`: a field read that a lambda,
    /// a predicate or a task in `expr` makes is a read of the whole. `true` for an expression the
    /// index lacks.
    #[must_use]
    pub fn field_read_in(self, index: usize, expr: &Expr) -> bool {
        let Some(&place) = self.index.places.get(&std::ptr::from_ref(expr)) else {
            return true;
        };
        self.uses.is_some_and(|uses| {
            meets(&uses.whole, place)
                || uses.fields.as_ref().is_some_and(|fields| {
                    let of = self.index.fields.get(&(self.name, index));
                    of.is_some_and(|of| meets(of, place)) || fields.captured(place)
                })
        })
    }

    /// Whether a binder in `stretch` has the name.
    #[must_use]
    pub fn bound_in(self, stretch: Stretch) -> bool {
        self.uses.is_some_and(|uses| meets(&uses.bound, stretch))
    }
}

/// A step of the pass, the last one pushed first.
enum Step<'e> {
    /// Numbers an expression, and what is in it.
    Enter(&'e Expr),
    /// The same for the body of a lambda, a `checked` predicate or a task.
    Capture(&'e Expr),
    /// The `on stop` block of a loop, after its body.
    OnStop(&'e OnStop),
    /// The end of an expression, with the number at its start.
    Leave(&'e Expr, u32),
    /// The end of a capture, with the one around it.
    Release(u32),
}

/// One pass of [`LastUse::add`].
struct Pass<'i, 'e, 'r> {
    index: &'i mut LastUse<'e>,
    /// What is left to do. A list on the heap, so that a body as deep as it is long takes none of
    /// the caller's stack, which can be a task's.
    steps: Vec<Step<'e>>,
    /// The number at the start of the innermost capture in progress.
    capture: u32,
    room: Room<'r>,
}

/// Appends `item`, doubling the storage of `list` when it is full and `room` allows it.
fn push<T>(list: &mut Vec<T>, item: T, room: Room<'_>) -> Result<(), NoRoom> {
    if list.len() == list.capacity() {
        let more = list.capacity().max(4);
        // The old storage is held until its items have moved.
        let bytes = list
            .capacity()
            .saturating_add(more)
            .saturating_mul(size_of::<T>());
        if !room(bytes) {
            return Err(NoRoom);
        }
        list.try_reserve_exact(more).map_err(|_| NoRoom)?;
    }
    list.push(item);
    Ok(())
}

/// Makes room in `map` for one entry more, doubling it when it is full and `room` allows it.
fn widen<K, V, S>(map: &mut HashMap<K, V, S>, room: Room<'_>) -> Result<(), NoRoom>
where
    K: Eq + std::hash::Hash,
    S: std::hash::BuildHasher,
{
    if map.len() == map.capacity() {
        // A table fills seven eighths of its slots, a power of two of them, each with one byte
        // of its own besides the entry.
        let slots = map
            .capacity()
            .saturating_add(1)
            .saturating_mul(8)
            .div_ceil(7)
            .checked_next_power_of_two()
            .unwrap_or(usize::MAX);
        if !room(slots.saturating_mul(size_of::<(K, V)>() + 1)) {
            return Err(NoRoom);
        }
        map.try_reserve(1).map_err(|_| NoRoom)?;
    }
    Ok(())
}

impl<'e> Pass<'_, 'e, '_> {
    /// The next number, taken.
    fn number(&mut self) -> Result<u32, NoRoom> {
        let number = self.index.next;
        self.index.next = number.checked_add(1).ok_or(NoRoom)?;
        Ok(number)
    }

    fn step(&mut self, step: Step<'e>) -> Result<(), NoRoom> {
        push(&mut self.steps, step, self.room)
    }

    /// The uses of `name`, made when it has none yet.
    fn uses(&mut self, name: &'e str) -> Result<&mut Uses, NoRoom> {
        widen(&mut self.index.names, self.room)?;
        Ok(self.index.names.entry(name).or_default())
    }

    fn bind(&mut self, name: &'e str) -> Result<(), NoRoom> {
        let (at, room) = (self.number()?, self.room);
        push(&mut self.uses(name)?.bound, at, room)
    }

    fn read(&mut self, name: &'e str) -> Result<(), NoRoom> {
        let (at, room) = (self.number()?, self.room);
        push(&mut self.uses(name)?.whole, at, room)
    }

    fn atom(&mut self, atom: &'e Atom) -> Result<(), NoRoom> {
        match atom {
            Atom::Var(name) => self.read(name),
            _ => Ok(()),
        }
    }

    fn atoms(&mut self, atoms: &'e [Atom]) -> Result<(), NoRoom> {
        atoms.iter().try_for_each(|atom| self.atom(atom))
    }

    fn field(&mut self, name: &'e str, index: usize) -> Result<(), NoRoom> {
        let (at, room, capture) = (self.number()?, self.room, self.capture);
        let uses = self.uses(name)?;
        if uses.fields.is_none() && !room(size_of::<Fields>()) {
            return Err(NoRoom);
        }
        let fields = uses.fields.get_or_insert_default();
        if fields.all.last().is_none_or(|&(_, last)| last != capture) {
            push(&mut fields.turns, at, room)?;
        }
        push(&mut fields.all, (at, capture), room)?;
        widen(&mut self.index.fields, room)?;
        push(
            self.index.fields.entry((name, index)).or_default(),
            at,
            room,
        )
    }

    /// What a loop visits, but for the condition of `for until`, which is a step.
    fn source(&mut self, source: &'e LoopSource) -> Result<(), NoRoom> {
        match source {
            LoopSource::List(list) => self.atom(list),
            LoopSource::Range { low, high, .. } => {
                self.atom(low)?;
                self.atom(high)
            }
            LoopSource::Until { .. } | LoopSource::Ever { within: None } => Ok(()),
            LoopSource::Ever {
                within: Some((deadline, _)),
            } => self.atom(deadline),
        }
    }

    /// The reads and the binders of `rhs`, and the step of its capture, if it makes one.
    fn rhs(&mut self, rhs: &'e Rhs) -> Result<(), NoRoom> {
        match rhs {
            Rhs::Atom(atom) | Rhs::Declassify { arg: atom, .. } => self.atom(atom),
            Rhs::Prim { args, .. }
            | Rhs::Call { args, .. }
            | Rhs::Op { args, .. }
            | Rhs::Construct { args, .. }
            | Rhs::List(args)
            | Rhs::Tuple(args) => self.atoms(args),
            Rhs::Apply { callee, args, .. } => {
                self.atom(callee)?;
                self.atoms(args)
            }
            Rhs::Field { value, index, .. } => match value {
                Atom::Var(name) => self.field(name, *index),
                _ => Ok(()),
            },
            Rhs::Checked {
                value,
                args,
                it,
                predicate,
                ..
            } => {
                self.atom(value)?;
                self.atoms(args)?;
                self.bind(it)?;
                self.step(Step::Capture(predicate))
            }
            Rhs::Lambda { params, body, .. } => {
                for (name, _) in params {
                    self.bind(name)?;
                }
                self.step(Step::Capture(body))
            }
        }
    }

    fn run(&mut self, step: Step<'e>) -> Result<(), NoRoom> {
        match step {
            Step::Enter(expr) => self.enter(expr),
            Step::Capture(expr) => {
                self.step(Step::Release(self.capture))?;
                // The number that entering `expr`, the next step, takes.
                self.capture = self.index.next;
                self.step(Step::Enter(expr))
            }
            Step::OnStop(on_stop) => {
                for (name, _) in &on_stop.state {
                    self.bind(name)?;
                }
                self.step(Step::Enter(&on_stop.body))
            }
            Step::Leave(expr, start) => {
                widen(&mut self.index.places, self.room)?;
                let end = self.index.next;
                self.index
                    .places
                    .insert(std::ptr::from_ref(expr), Stretch { start, end });
                Ok(())
            }
            Step::Release(capture) => {
                self.capture = capture;
                Ok(())
            }
        }
    }

    /// Numbers `expr`, its own reads and its own binders, and leaves the expressions in it as
    /// steps, pushed last to first.
    fn enter(&mut self, expr: &'e Expr) -> Result<(), NoRoom> {
        let start = self.number()?;
        self.step(Step::Leave(expr, start))?;
        match expr {
            Expr::Atom { atom, .. } => self.atom(atom),
            Expr::Let {
                name, value, body, ..
            } => {
                self.bind(name)?;
                self.step(Step::Enter(body))?;
                match value.as_ref() {
                    Bound::Rhs(rhs) => self.rhs(rhs),
                    Bound::Expr(inner) => self.step(Step::Enter(inner)),
                }
            }
            Expr::LetTuple {
                names, value, body, ..
            } => {
                self.atom(value)?;
                for (name, _) in names {
                    self.bind(name)?;
                }
                self.step(Step::Enter(body))
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                self.atom(cond)?;
                self.step(Step::Enter(otherwise))?;
                self.step(Step::Enter(then))
            }
            Expr::Case {
                scrutinee,
                arms,
                otherwise,
            } => {
                self.atom(scrutinee)?;
                if let Some(otherwise) = otherwise {
                    self.step(Step::Enter(otherwise))?;
                }
                for arm in arms.iter().rev() {
                    for name in arm.binds.iter().flatten() {
                        self.bind(name)?;
                    }
                    self.step(Step::Enter(&arm.body))?;
                }
                Ok(())
            }
            Expr::Fail { args, .. } => self.atoms(args),
            Expr::Exit { state, .. } => self.atoms(state),
            Expr::Handle {
                body,
                error,
                handler,
            } => {
                self.bind(error)?;
                self.step(Step::Enter(handler))?;
                self.step(Step::Enter(body))
            }
            Expr::Attempt { body, .. } | Expr::Quiet { body, .. } => self.step(Step::Enter(body)),
            Expr::Within { deadline, body, .. } => {
                self.atom(deadline)?;
                self.step(Step::Enter(body))
            }
            Expr::Tasks { bound, body, .. } => {
                if let Some((bound, _)) = bound {
                    self.atom(bound)?;
                }
                self.step(Step::Enter(body))
            }
            Expr::Start { task, rights, .. } => {
                for name in rights {
                    self.read(name)?;
                }
                self.step(Step::Capture(task))
            }
            Expr::Loop {
                source,
                var,
                state,
                init,
                body,
                on_stop,
                ..
            } => {
                self.source(source)?;
                self.atoms(init)?;
                self.bind(&var.0)?;
                for (name, _) in state {
                    self.bind(name)?;
                }
                // The `on stop` block last, so that the stretch from the loop to its body has
                // the binders that each iteration binds anew, and no other.
                if let Some(on_stop) = on_stop {
                    self.step(Step::OnStop(on_stop))?;
                }
                self.step(Step::Enter(body))?;
                self.condition(source)
            }
            Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => tasks
                .iter()
                .rev()
                .try_for_each(|task| self.step(Step::Capture(task))),
            Expr::TogetherFor {
                source, var, task, ..
            } => {
                self.source(source)?;
                self.bind(&var.0)?;
                self.step(Step::Capture(task))?;
                self.condition(source)
            }
            // A `with` binds nothing among the values: a capability lives apart from them
            // (`spec/11 §2`, `H` and `ρ`), so its name says nothing of a value of that name.
            Expr::With { source, body, .. } => {
                if let Source::Handler { args, .. } = source {
                    self.atoms(args)?;
                }
                self.step(Step::Enter(body))
            }
            Expr::Unreachable { .. } => Ok(()),
        }
    }

    /// The step of the condition of `for until`.
    fn condition(&mut self, source: &'e LoopSource) -> Result<(), NoRoom> {
        match source {
            LoopSource::Until { cond, .. } => self.step(Step::Enter(cond)),
            _ => Ok(()),
        }
    }
}
