//! The bindings of the enclosing scope that a construct updates, read from its syntax: an `if`
//! or a `when` that updates one is a join that binds it afresh (`spec/17 §4`). Elaboration
//! builds that join, and the checker places its flows (ADR 0103 rule 6). Linear in the
//! construct, times the bindings it declares and updates.

use una_syntax::ast::{
    Block, BlockExpr, Body, Convention, ElseBranch, Expr, ExprKind, Ident, IfBlock, LetValue, Stmt,
};

use super::memory::place_root;

/// The text of an identifier.
type NameOf<'n, 's> = &'n dyn Fn(&Ident) -> &'s str;

/// The names that `expr` updates and does not declare, `declared` included, in order of first
/// update, added to `found`.
pub(crate) fn in_block_expr(
    name: NameOf<'_, '_>,
    expr: &BlockExpr,
    declared: &[String],
    found: &mut Vec<String>,
) {
    match expr {
        BlockExpr::If(block) => in_if(name, block, declared, found),
        BlockExpr::TogetherFor(together) => {
            let mut inner = declared.to_vec();
            inner.push(name(&together.var).to_owned());
            in_block(name, &together.block, &inner, found);
        }
        // A branch updates no binding declared outside it (U2023).
        BlockExpr::FirstOf(_) => {}
        BlockExpr::When(when) => {
            for arm in &when.arms {
                if let Body::Block(block) = &arm.body {
                    in_block(name, block, declared, found);
                }
            }
        }
    }
}

fn in_if(name: NameOf<'_, '_>, block: &IfBlock, declared: &[String], found: &mut Vec<String>) {
    in_block(name, &block.then_block, declared, found);
    match block.otherwise.as_ref() {
        ElseBranch::Block(otherwise) => in_block(name, otherwise, declared, found),
        ElseBranch::If(next) => in_if(name, next, declared, found),
    }
}

/// [`in_block_expr`] of a block.
pub(crate) fn in_block(
    name: NameOf<'_, '_>,
    block: &Block,
    declared: &[String],
    found: &mut Vec<String>,
) {
    let mut local = declared.to_vec();
    for stmt in &block.stmts {
        match stmt {
            Stmt::Let(stmt) => {
                in_value(name, &stmt.value, &local, found);
                local.push(name(&stmt.name).to_owned());
            }
            Stmt::Assign(stmt) => {
                in_value(name, &stmt.value, &local, found);
                if let Some((root, _)) = place_root(&stmt.place) {
                    note_update(name(root), &local, found);
                }
            }
            Stmt::IfThen(stmt) => in_block(name, &stmt.block, &local, found),
            Stmt::For(stmt) => {
                let mut inner = local.clone();
                inner.push(name(&stmt.var).to_owned());
                in_block(name, &stmt.block, &inner, found);
            }
            Stmt::Together(stmt) => {
                let before = local.clone();
                for branch in &stmt.body {
                    if let Stmt::Let(branch) = branch {
                        in_value(name, &branch.value, &before, found);
                        local.push(name(&branch.name).to_owned());
                    }
                }
            }
            Stmt::Handled(handled) => {
                for place in edit_places_written(&handled.expr) {
                    if let Some((root, _)) = place_root(place) {
                        note_update(name(root), &local, found);
                    }
                }
            }
            Stmt::BlockExpr(expr) => in_block_expr(name, expr, &local, found),
            Stmt::Stop(_) | Stmt::Skip(_) => {}
            Stmt::Until(stmt) => in_block(name, &stmt.block, &local, found),
            Stmt::Ever(stmt) => {
                in_block(name, &stmt.block, &local, found);
                if let Some(on_stop) = &stmt.on_stop {
                    in_block(name, &on_stop.block, &local, found);
                }
            }
            Stmt::OnStop(on_stop) => in_block(name, &on_stop.block, &local, found),
            Stmt::Tasks(stmt) => in_block(name, &stmt.block, &local, found),
            // A started task updates no binding declared outside it (U2023).
            Stmt::Start(_) => {}
        }
    }
}

fn in_value(name: NameOf<'_, '_>, value: &LetValue, declared: &[String], found: &mut Vec<String>) {
    match value {
        LetValue::Handled(handled) => {
            for place in edit_places_written(&handled.expr) {
                if let Some((root, _)) = place_root(place) {
                    note_update(name(root), declared, found);
                }
            }
        }
        LetValue::BlockExpr(expr) => in_block_expr(name, expr, declared, found),
    }
}

/// The `edit` places of a call as written, without its resolution.
fn edit_places_written(expr: &Expr) -> Vec<&Expr> {
    let mut places = Vec::new();
    let args = match &expr.kind {
        ExprKind::Call { args, .. } => args,
        ExprKind::MethodCall {
            receiver,
            target,
            args,
            ..
        } => {
            if *receiver == Some(Convention::Edit) {
                places.push(target.as_ref());
            }
            args
        }
        _ => return places,
    };
    places.extend(
        args.iter()
            .filter(|a| a.marker == Some(Convention::Edit))
            .map(|a| &a.value),
    );
    places
}

/// Records an update of `name`, unless it is declared in the construct.
fn note_update(name: &str, declared: &[String], found: &mut Vec<String>) {
    if !declared.iter().any(|d| d == name) && !found.iter().any(|f| f == name) {
        found.push(name.to_owned());
    }
}
