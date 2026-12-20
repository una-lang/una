//! The canonical form of ADR 0020, rule by rule.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use pretty_assertions::assert_eq;
use una_syntax::{Interner, KeywordSet, SourceDb, lex, lex_in, parse};

/// The canonical form of `text`, which must lex and parse without errors; also checks that
/// formatting the result again changes nothing.
fn fmt(text: &str) -> String {
    let once = format_once(text);
    assert_eq!(format_once(&once), once, "formatting is not idempotent");
    once
}

fn fmt_in(text: &str, keywords: KeywordSet) -> String {
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "{:?} {:?}\n{text}",
        lexed.errors,
        parsed.errors
    );
    una_fmt::format(db.file(id), &lexed, &parsed.file, &interner)
}

fn format_once(text: &str) -> String {
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex(db.file(id), id, &mut interner);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "{:?} {:?}\n{text}",
        lexed.errors,
        parsed.errors
    );
    una_fmt::format(db.file(id), &lexed, &parsed.file, &interner)
}

/// The canonical form of the declarations `body`, after `module t` and a blank line.
fn decls(body: &str) -> String {
    fmt(&format!("module t\n\n{body}"))
        .strip_prefix("module t\n\n")
        .unwrap()
        .to_owned()
}

#[test]
fn canonical_text_is_unchanged() {
    let text = "module t\n\npub f(x: Int) -> Int = x + 1\n";
    assert_eq!(fmt(text), text);
}

#[test]
fn spacing_between_tokens() {
    let cases = [
        (
            "pub f(x:Int)->Int=x+1*2\n",
            "pub f(x: Int) -> Int = x + 1 * 2\n",
        ),
        (
            "f ( a : Int , b : Int ) -> Bool = a<b and not(b==a)\n",
            "f(a: Int, b: Int) -> Bool = a < b and not (b == a)\n",
        ),
        (
            "first [T] (xs : List [T]) -> Option [T] = xs . first ( )\n",
            "first[T](xs: List[T]) -> Option[T] = xs.first()\n",
        ),
        (
            "f(a: secret [PII, Location] Phone, b: [ Int ]) -> internal Hashed = h(a)\n",
            "f(a: secret[PII, Location] Phone, b: [Int]) -> internal Hashed = h(a)\n",
        ),
        ("kind P = Int in 0 .. 100\n", "kind P = Int in 0..100\n"),
        ("kind P = Int in - 5 ..< 5\n", "kind P = Int in -5..<5\n"),
        (
            "f(x: Int) -> Int = - 1 + - x - - x\n",
            "f(x: Int) -> Int = -1 + -x - -x\n",
        ),
        ("f(x: Int) -> Int = - - x\n", "f(x: Int) -> Int = - -x\n"),
        (
            "f(x: Int) -> Int = ( - x ) * 2\n",
            "f(x: Int) -> Int = (-x) * 2\n",
        ),
        (
            "f() -> Text = \"a { x . y } b\"\n",
            "f() -> Text = \"a {x.y} b\"\n",
        ),
        (
            "f() -> Text = \"{a}{ b }\\t\\u{41}\"\n",
            "f() -> Text = \"{a}{b}\\t\\u{41}\"\n",
        ),
        ("f() -> Int = 1_000_000\n", "f() -> Int = 1_000_000\n"),
        (
            "f(g: fn (Int) -> Int uses @log : Log [ write ] fails E) -> Int = g(1)\n",
            "f(g: fn(Int) -> Int uses @log: Log[write] fails E) -> Int = g(1)\n",
        ),
        (
            "f(x: Int) -> Int = checked (x , it > 0) else fail Bad ( at : 1 )\n",
            "f(x: Int) -> Int = checked(x, it > 0) else fail Bad(at: 1)\n",
        ),
        (
            "f(xs: List[Int]) -> List[Int] = map(xs, fn (x) -> x * 2)\n",
            "f(xs: List[Int]) -> List[Int] = map(xs, fn(x) -> x * 2)\n",
        ),
        (
            "f() -> Unit = @log . write ( \"a\" )\n",
            "f() -> Unit = @log.write(\"a\")\n",
        ),
        (
            "f(x: Int) -> Bool = x is Some and x in 0..9\n",
            "f(x: Int) -> Bool = x is Some and x in 0..9\n",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(decls(source), expected, "{source}");
    }
}

#[test]
fn lines_continued_inside_brackets_are_joined() {
    assert_eq!(
        decls("f() -> Int = g(1,\n    2,\n  3)\n"),
        "f() -> Int = g(1, 2, 3)\n"
    );
    assert_eq!(
        decls("f() -> List[Int] = [\n  1,\n  2\n]\n"),
        "f() -> List[Int] = [1, 2]\n"
    );
}

/// The canonical form of `text` in edition 0.4, where long lines wrap (ADR 0125, amendment of
/// 2026-10-25); also checks that formatting the result again changes nothing.
fn fmt_0_4(text: &str) -> String {
    let once = fmt_in(text, KeywordSet::V0_4);
    assert_eq!(
        fmt_in(&once, KeywordSet::V0_4),
        once,
        "formatting is not idempotent"
    );
    once
}

/// The canonical form of the declarations `body` in edition 0.4, after `module t` and a blank
/// line.
fn decls_0_4(body: &str) -> String {
    fmt_0_4(&format!("module t\n\n{body}"))
        .strip_prefix("module t\n\n")
        .unwrap()
        .to_owned()
}

#[test]
fn wraps_at_legal_argument_and_element_separators() {
    let a = "a".repeat(60);
    let b = "b".repeat(60);
    assert_eq!(
        decls_0_4(&format!("f() -> Int = g({a}, {b})\n")),
        format!("f() -> Int = g({a},\n  {b}\n)\n")
    );

    let a = "a".repeat(42);
    let b = "b".repeat(42);
    let c = "c".repeat(42);
    assert_eq!(
        decls_0_4(&format!("f() -> Int = g({a}, {b}, {c})\n")),
        format!("f() -> Int = g({a},\n  {b}, {c}\n)\n")
    );

    // Only the inner separator fits on the first line, so the inner group wraps; its closer
    // returns to its opener's level, one deeper than the line, and the rest follows it.
    let a = "a".repeat(52);
    let b = "b".repeat(52);
    assert_eq!(
        decls_0_4(&format!("f() -> Int = g(h({a}, {b}), 1)\n")),
        format!("f() -> Int = g(h({a},\n    {b}\n  ), 1)\n")
    );

    let a = "a".repeat(50);
    let b = "b".repeat(50);
    let c = "c".repeat(50);
    let d = "d".repeat(50);
    assert_eq!(
        decls_0_4(&format!("f() -> Int = outer(inner({a}, {b}), {c}, {d})\n")),
        format!("f() -> Int = outer(inner({a},\n    {b}\n  ), {c},\n  {d}\n)\n")
    );

    let values = format!(
        "[{}]",
        (0..24)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert_eq!(
        decls_0_4(&format!("f() -> List[Int] = {values}\n")),
        "f() -> List[Int] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,\n  22, 23\n]\n"
    );

    let arguments = (0..1_000)
        .map(|i| format!("item_{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let formatted = decls_0_4(&format!("f() -> Int = g({arguments})\n"));
    assert!(formatted.lines().all(|line| line.chars().count() <= 100));
}

#[test]
fn wrapping_breaks_the_outermost_separator_that_fits() {
    // ADR 0125, amendment of 2026-10-25: of the separators that keep the line within the
    // target, the outermost one, the latest on a tie. Inner groups break only when no outer
    // separator fits.

    // Type arguments: the commas inside `Map[...]` fit too, but the parameter list is outer.
    assert_eq!(
        decls_0_4(
            "pub merge(first_index: Map[Text, List[Int]], second_index: Map[Text, List[Int]], limit: Int) -> Int = limit\n"
        ),
        "pub merge(first_index: Map[Text, List[Int]], second_index: Map[Text, List[Int]],\n  limit: Int\n) -> Int = limit\n"
    );

    // Lambda parameters: `fn(best, price)` stays whole, and the call's argument list wraps.
    assert_eq!(
        decls_0_4(
            "pub largest[T: Ord](prices: List[T], floor: T) -> T = prices.fold(initial: floor, step: fn(best, price) -> max(best, b: price))\n"
        ),
        "pub largest[T: Ord](prices: List[T], floor: T) -> T = prices.fold(initial: floor,\n  step: fn(best, price) -> max(best, b: price)\n)\n"
    );

    // Parameter list against body: both lists are outermost, and the body's separator is the
    // latest that fits.
    assert_eq!(
        decls_0_4(
            "pub total(prices: List[Int], discount: Int) -> Int = prices.fold(initial: 0, step: fn(sum, price) -> sum + price - discount)\n"
        ),
        "pub total(prices: List[Int], discount: Int) -> Int = prices.fold(initial: 0,\n  step: fn(sum, price) -> sum + price - discount\n)\n"
    );

    // When only the parameter list has a separator that fits, it wraps, and the rest of the
    // header follows its closer.
    assert_eq!(
        decls_0_4(
            "pub schedule(first_starting_moment: Int, second_starting_moment: Int, third_starting_moment: Int) -> Int = 0\n"
        ),
        "pub schedule(first_starting_moment: Int, second_starting_moment: Int,\n  third_starting_moment: Int\n) -> Int = 0\n"
    );
}

#[test]
fn wrapping_counts_unicode_scalars_and_does_not_split_indivisible_tokens() {
    let at_limit = format!(
        "f() -> Int = g(\"{}\", \"{}\")\n",
        "🙂".repeat(50),
        "🙂".repeat(28)
    );
    let at_limit = decls_0_4(&at_limit);
    assert_eq!(at_limit.lines().count(), 1);
    assert_eq!(at_limit.trim_end().chars().count(), 100);

    let over_limit = format!(
        "f() -> Int = g(\"{}\", \"{}\")\n",
        "🙂".repeat(50),
        "🙂".repeat(29)
    );
    let over_limit = decls_0_4(&over_limit);
    assert_eq!(over_limit.lines().count(), 3);
    assert!(over_limit.lines().all(|line| line.chars().count() <= 100));

    let indivisible = format!("f() -> Text = \"{}\"\n", "🙂".repeat(120));
    let formatted = decls_0_4(&indivisible);
    assert_eq!(formatted.lines().count(), 1);
    assert!(formatted.trim_end().chars().count() > 100);
}

#[test]
fn commas_inside_text_interpolation_are_not_separators() {
    // A text literal holds no line break: only the call's own separator wraps, and the line
    // before it may exceed the target.
    let line = "f(x: Int) -> Text = join(\"{max(x, b: 1)} and {max(x, b: 2)} and {max(x, b: 3)} and {max(x, b: 4)} and more\", sep: \"-\")\n";
    assert_eq!(
        decls_0_4(line),
        "f(x: Int) -> Text = join(\"{max(x, b: 1)} and {max(x, b: 2)} and {max(x, b: 3)} and {max(x, b: 4)} and more\",\n  sep: \"-\"\n)\n"
    );
    let only_inside = "f(x: Int) -> Text = \"{max(x, b: 1)} and {max(x, b: 2)} and {max(x, b: 3)} and {max(x, b: 4)} and {max(x, b: 5)}\"\n";
    assert_eq!(decls_0_4(only_inside), only_inside);
}

#[test]
fn wrapped_import_lists_keep_their_names_sorted() {
    let wrapped = "module t\n\nimport shop.catalog (Aisle, Basket, Catalog, Discount, Inventory, Price, Product, Receipt, Shelf,\n  Supplier, Warehouse\n)\n";
    assert_eq!(
        fmt_0_4(
            "module t\n\nimport shop.catalog (Warehouse, Supplier, Shelf, Receipt, Product, Price, Inventory, Discount, Catalog, Basket, Aisle)\n"
        ),
        wrapped
    );
    assert_eq!(fmt_0_4(wrapped), wrapped);
}

#[test]
fn a_line_inside_a_nested_block_wraps_from_its_own_indentation() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    assert_eq!(
        decls_0_4(&format!(
            "f(x: Option[Int]) -> Int\n=\n  when x\n    is Some(v) -> combine({a}, {b}, v)\n    is None -> 0\n"
        )),
        format!(
            "f(x: Option[Int]) -> Int\n=\n  when x\n    is Some(v) -> combine({a},\n      {b}, v\n    )\n    is None -> 0\n"
        )
    );
}

#[test]
fn a_minus_after_a_contextual_word_is_unary() {
    // `spec/15`: no space after a unary `-`. The words `until` after `for`, `decreases`,
    // `within` and `most` are names to the lexer (`spec/01 §5`); where they introduce an
    // expression, a `-` after them starts an operand (#2474).
    let cases = [
        (
            "f(start: Int) -> Int\n=\n  let edit x = start\n  for until - x < 0 and - x > 1 decreases 127 - x\n    x = x + 1\n  x\n",
            "f(start: Int) -> Int\n=\n  let edit x = start\n  for until -x < 0 and -x > 1 decreases 127 - x\n    x = x + 1\n  x\n",
        ),
        (
            "f(start: Int) -> Int\n=\n  let edit x = start\n  for until x - 1 < 0 decreases - x\n    x = x + 1\n  x\n",
            "f(start: Int) -> Int\n=\n  let edit x = start\n  for until x - 1 < 0 decreases -x\n    x = x + 1\n  x\n",
        ),
        (
            "f(d: Int) -> Unit\n=\n  for ever within - d\n    stop\n",
            "f(d: Int) -> Unit\n=\n  for ever within -d\n    stop\n",
        ),
        (
            "f(n: Int) -> Unit\n=\n  tasks at most - n at once\n    g()\n",
            "f(n: Int) -> Unit\n=\n  tasks at most -n at once\n    g()\n",
        ),
        (
            "f(d: Int) -> Unit\n=\n  let r = attempt g() within - d\n  r\n",
            "f(d: Int) -> Unit\n=\n  let r = attempt g() within -d\n  r\n",
        ),
        // A name spelled like a contextual word stays an operand.
        (
            "f(until: Int, decreases: Int) -> Int = until - decreases - 1\n",
            "f(until: Int, decreases: Int) -> Int = until - decreases - 1\n",
        ),
        (
            "f(at: Int, most: Int) -> Int = at - 1 + most - 1\n",
            "f(at: Int, most: Int) -> Int = at - 1 + most - 1\n",
        ),
        (
            "f(xs: List[Int]) -> Unit\n=\n  for until in xs\n    g(until - 1)\n",
            "f(xs: List[Int]) -> Unit\n=\n  for until in xs\n    g(until - 1)\n",
        ),
        // Keywords that introduce an expression were already right; keep them so.
        (
            "f(x: Int) -> Int\n  requires - x < 0\n  ensures - result > 0\n=\n  if - x > 0 then - x else - 1\n",
            "f(x: Int) -> Int\n  requires -x < 0\n  ensures -result > 0\n=\n  if -x > 0 then -x else -1\n",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(decls_0_4(source), expected, "{source}");
        assert_eq!(decls_0_4(expected), expected, "{expected}");
    }
}

#[test]
fn soft_wrapping_is_the_canonical_form_of_edition_0_4_only() {
    // ADR 0125, amendment of 2026-10-25: editions 0.1 to 0.3 keep their canonical form, so a
    // long line that was canonical stays canonical there, and the same file wraps in 0.4.
    let a = "a".repeat(60);
    let b = "b".repeat(60);
    let long = format!("module t\n\nf() -> Int = g({a}, {b})\n");
    let wrapped = format!("module t\n\nf() -> Int = g({a},\n  {b}\n)\n");
    for edition in [KeywordSet::V0_1, KeywordSet::V0_2, KeywordSet::V0_3] {
        assert_eq!(fmt_in(&long, edition), long);
        // A wrapped line is joined again, as before.
        assert_eq!(fmt_in(&wrapped, edition), long);
    }
    assert_eq!(fmt(&long), long);
    assert_eq!(fmt_0_4(&long), wrapped);
}

#[test]
fn a_comment_after_a_wrapped_call_keeps_its_line_breaks() {
    // ADR 0125 rule 4: a comment at the end of a logical line keeps its source line breaks in
    // edition 0.4, continuation lines one level deeper, so it never joins the call again.
    let a = "a".repeat(60);
    let b = "b".repeat(60);
    let commented = format!("module t\n\nf() -> Int = g({a},\n  {b}\n) -- the total\n");
    assert_eq!(
        fmt_0_4(&commented),
        format!("module t\n\nf() -> Int = g({a},\n  {b}\n  ) -- the total\n")
    );
    // On one line, the comment keeps the line whole: it is not wrapped.
    let one_line = format!("module t\n\nf() -> Int = g({a}, {b}) -- the total\n");
    assert_eq!(fmt_0_4(&one_line), one_line);
    // Editions 0.1 to 0.3 join the line, as before.
    for edition in [KeywordSet::V0_1, KeywordSet::V0_2, KeywordSet::V0_3] {
        assert_eq!(fmt_in(&commented, edition), one_line);
    }

    let comment = "-- keep this comment on its original physical line";
    assert_eq!(
        decls_0_4(&format!("f() -> Int = g({a},\n  {comment}\n  {b})\n")),
        format!("f() -> Int = g({a},\n  {comment}\n  {b})\n")
    );
    // A constructor out of order on such a line is printed one argument per line (ADR 0020,
    // amendment of 2026-12-04, item 3).
    let kinds = "kind Pair\n  first: Text\n  second: Text\n\n";
    assert_eq!(
        decls_0_4(&format!(
            "{kinds}f() -> Pair = Pair(second: \"{a}\",\n  first: \"{b}\"\n) -- the pair\n"
        )),
        format!("{kinds}f() -> Pair = Pair(\n  first: \"{b}\",\n  second: \"{a}\") -- the pair\n")
    );
}

#[test]
fn blank_lines_between_top_level_items() {
    assert_eq!(
        fmt(
            "module t\nimport a.b (x)\n\n\nimport c.d (y)\nf() -> Int = 1\ng() -> Int = 2\n\n\n\nh() -> Int = 3\n\n\n"
        ),
        "module t\n\nimport a.b (x)\nimport c.d (y)\n\nf() -> Int = 1\n\ng() -> Int = 2\n\nh() -> Int = 3\n"
    );
}

#[test]
fn blank_lines_inside_declarations() {
    assert_eq!(
        decls("f(x: Int) -> Int\n\n  requires x > 0\n\n=\n\n  let a = x\n\n\n  let b = a\n  b\n"),
        "f(x: Int) -> Int\n  requires x > 0\n=\n  let a = x\n\n  let b = a\n  b\n"
    );
    assert_eq!(
        decls("f(x: Int) -> Int\n=\n  when x\n\n    is 1 -> 1\n\n    else -> 2\n"),
        "f(x: Int) -> Int\n=\n  when x\n    is 1 -> 1\n\n    else -> 2\n"
    );
}

#[test]
fn a_function_without_clauses_whose_body_is_one_line_uses_the_short_form() {
    assert_eq!(
        decls("f(x: Int) -> Int\n=\n  x * 2\n"),
        "f(x: Int) -> Int = x * 2\n"
    );
    let long = [
        "f(x: Int) -> Int\n  requires x > 0\n=\n  x\n",
        "f(x: Int) -> Int\n=\n  let y = x\n  y\n",
        "f() -> Int\n=\n  g()\n    if error use 0\n",
        "f() -> Unit\n=\n  g() with @log = @audit\n",
        "f(x: Int) -> Int\n=\n  when x\n    else -> 1\n",
        "f(x: Int) -> Int\n=\n  if x > 0\n    1\n  else\n    2\n",
    ];
    for text in long {
        assert_eq!(decls(text), text);
    }
}

#[test]
fn predicates_handler_operations_and_arms_put_a_one_line_body_on_their_line() {
    assert_eq!(
        decls("predicate reflect small(n: Int) -> Bool =\n  n < 10\n"),
        "predicate reflect small(n: Int) -> Bool = n < 10\n"
    );
    assert_eq!(
        decls("handler h() for Log\n  op write(line) =\n    unit\n"),
        "handler h() for Log\n  op write(line) = unit\n"
    );
    assert_eq!(
        decls(
            "f(x: Int) -> Int\n=\n  when x\n    is 1 ->\n      10\n    else ->\n      let y = x\n      y\n"
        ),
        "f(x: Int) -> Int\n=\n  when x\n    is 1 -> 10\n    else ->\n      let y = x\n      y\n"
    );
}

#[test]
fn a_sum_has_a_leading_bar_only_with_one_variant() {
    assert_eq!(
        decls("kind Size = | Small | Large\n"),
        "kind Size = Small | Large\n"
    );
    assert_eq!(decls("kind One = | Only\n"), "kind One = | Only\n");
    assert_eq!(
        decls("kind Shape =| Circle(r: Int)|Square(s: Int)\n"),
        "kind Shape = Circle(r: Int) | Square(s: Int)\n"
    );
}

#[test]
fn constructor_arguments_follow_the_declaration() {
    // spec/04 §3.4; kinds and variants declared in the same file.
    let kinds = "kind Point\n  x: Int\n  y: Int\n\nkind Shape = Rect(w: Int, h: Int) | Dot\n\n";
    let cases = [
        (
            "f() -> Point = Point(y: 2, x: 1)\n",
            "f() -> Point = Point(x: 1, y: 2)\n",
        ),
        (
            "f(x: Int, y: Int) -> Point = Point(y, x)\n",
            "f(x: Int, y: Int) -> Point = Point(x, y)\n",
        ),
        (
            "f() -> Shape = Rect(h: 1, w: 2)\n",
            "f() -> Shape = Rect(w: 2, h: 1)\n",
        ),
        (
            "f() -> Int = g(p: Point(y: Point(y: 1, x: 2).x, x: 3))\n",
            "f() -> Int = g(p: Point(x: 3, y: Point(x: 2, y: 1).x))\n",
        ),
        // Unchanged: an unlabeled argument, an unknown label, a repeated label.
        (
            "f() -> Point = Point(2, x: 1)\n",
            "f() -> Point = Point(2, x: 1)\n",
        ),
        (
            "f() -> Point = Point(z: 2, x: 1)\n",
            "f() -> Point = Point(z: 2, x: 1)\n",
        ),
        (
            "f() -> Point = Point(y: 2, y: 1)\n",
            "f() -> Point = Point(y: 2, y: 1)\n",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(
            decls(&format!("{kinds}{source}")),
            format!("{kinds}{expected}"),
            "{source}"
        );
    }
    let failing = "kind E = | Bad(code: Int, reason: Text)\n\nf() -> Int\n  fails E\n=\n  fail Bad(reason: \"x\", code: 1)\n";
    assert_eq!(
        decls(failing),
        "kind E = | Bad(code: Int, reason: Text)\n\nf() -> Int\n  fails E\n=\n  fail Bad(code: 1, reason: \"x\")\n"
    );
    // An imported name is not reordered until M3 resolves it.
    assert_eq!(
        fmt(
            "module t\n\nimport a.b (Point)\n\nkind Point\n  x: Int\n  y: Int\n\nf() -> Point = Point(y: 2, x: 1)\n"
        ),
        "module t\n\nimport a.b (Point)\n\nkind Point\n  x: Int\n  y: Int\n\nf() -> Point = Point(y: 2, x: 1)\n"
    );
}

#[test]
fn imports_are_sorted() {
    assert_eq!(
        fmt(
            "module t\n\nimport std.testing (fake_hash)\nimport events.types (parse_phone, Phone)\nimport events.keys (b, A, a)\n"
        ),
        "module t\n\nimport events.keys (A, a, b)\nimport events.types (Phone, parse_phone)\nimport std.testing (fake_hash)\n"
    );
}

#[test]
fn comments_keep_their_text_and_place() {
    let text = "-- test: a directive block\n-- spec: spec/01 §3\nmodule t\n\n--- Doc for f.\n--- Second line.\npub f(x: Int) -> Int -- trailing\n  requires x > 0\n=\n  -- inside the body\n  let y = x\n\n  -- before the result\n  y\n\n-- A section header.\n\ng() -> Int = 1\n-- The end.\n";
    assert_eq!(fmt(text), text);
}

#[test]
fn comment_spacing_and_indentation_are_canonical() {
    assert_eq!(
        decls("f() -> Int = 1   -- note   \n"),
        "f() -> Int = 1 -- note\n"
    );
    assert_eq!(
        decls("f(x: Int) -> Int\n=\n   -- three spaces\n  let y = x\n -- one space\n  y\n"),
        "f(x: Int) -> Int\n=\n  -- three spaces\n  let y = x\n  -- one space\n  y\n"
    );
}

#[test]
fn a_comment_at_level_zero_leads_the_next_declaration() {
    assert_eq!(
        decls("f() -> Int = 1\n-- about g\ng() -> Int = 2\n"),
        "f() -> Int = 1\n\n-- about g\ng() -> Int = 2\n"
    );
    assert_eq!(
        decls("f(x: Int) -> Int\n=\n  let y = x\n  y\n  -- end of f\ng() -> Int = 2\n"),
        "f(x: Int) -> Int\n=\n  let y = x\n  y\n  -- end of f\n\ng() -> Int = 2\n"
    );
}

#[test]
fn a_comment_inside_a_line_keeps_its_breaks_and_blocks_rewrites() {
    // The formatter never moves a comment to another line. A line with a
    // comment inside keeps its breaks, continuation lines one level deeper.
    assert_eq!(
        decls("f() -> Int = g(1, -- first\n        2,\n    3)\n"),
        "f() -> Int = g(1, -- first\n  2,\n  3)\n"
    );
    assert_eq!(
        decls("f() -> Int = g(\n      -- the only argument\n  1)\n"),
        "f() -> Int = g(\n  -- the only argument\n  1)\n"
    );
    // No merge into the short form across a comment.
    let long = "--- Doc.\nf() -> Int -- signature\n= -- equals\n  -- body\n  1 -- one\n";
    assert_eq!(decls(long), long);
    // No reordering across a comment.
    let kinds = "kind Point\n  x: Int\n  y: Int\n\n";
    let call = "f() -> Point = Point(y: 2, -- y first\n  x: 1)\n";
    assert_eq!(decls(&format!("{kinds}{call}")), format!("{kinds}{call}"));
    // A trailing comment after the body line does not block the short form.
    assert_eq!(
        decls("f() -> Int\n=\n  1 -- one\n"),
        "f() -> Int = 1 -- one\n"
    );
}

#[test]
fn line_breaks_are_line_feeds_and_the_file_ends_with_one() {
    assert_eq!(
        fmt("module t\r\n\r\nf() -> Int = 1\r\n"),
        "module t\n\nf() -> Int = 1\n"
    );
    assert_eq!(
        fmt("module t\n\nf() -> Int = 1"),
        "module t\n\nf() -> Int = 1\n"
    );
}

/// The canonical form of `text` in edition 0.2, formatted once.
fn format_0_2(text: &str) -> String {
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_2);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "{:?} {:?}\n{text}",
        lexed.errors,
        parsed.errors
    );
    una_fmt::format(db.file(id), &lexed, &parsed.file, &interner)
}

#[test]
fn a_single_call_with_edit_or_take_keeps_its_block_form() {
    // `spec/15 §4`, `spec/17 §3` rule 5: the call is legal only as a statement.
    let kept = [
        "module t\n\nf(xs: List[Int]) -> Int\n=\n  eat(take xs)\n",
        "module t\n\nf(edit n: Int) -> Unit\n=\n  inc(edit n)\n",
        "module t\n\nf(edit t: Tally) -> Unit\n=\n  edit t.add(by: 1)\n",
        "module t\n\nf(k: Int, edit n: Int) -> Unit\n=\n  when k\n    is 1 ->\n      inc(edit n)\n    else -> unit\n",
    ];
    for text in kept {
        assert_eq!(format_0_2(text), text);
    }
}

/// The canonical form of `text` in `keywords`, after checking that it parses and that
/// formatting it again changes nothing.
fn fixpoint_in(text: &str, keywords: KeywordSet) -> String {
    let once = fmt_in(text, keywords);
    assert_eq!(fmt_in(&once, keywords), once, "not a fixpoint:\n{text}");
    once
}

#[test]
fn a_trailing_comment_never_makes_a_reordered_or_merged_line_unparsable() {
    // #2661: in editions 0.4 and later a comment at the end of a logical line keeps its source
    // line breaks (ADR 0125 rule 4). A reordering of rule 6 whose arguments span source lines
    // is printed one argument per line (ADR 0020, amendment of 2026-12-04, item 3), and the
    // lines that rule 4 merges stay joined, or the output would not parse (`Point(` / `, y: 2`
    // / `x: 1` / `) -- trailing`, and `f() -> Int` / `=` / `1`).
    let kinds = "module t\n\nkind Point\n  x: Int\n  y: Int\n\n";
    let cases = [
        // After `)`: one argument per line, the comment after the closer.
        (
            "f() -> Point = Point(y: 2,\n  x: 1) -- trailing\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2) -- trailing\n",
        ),
        // On one line: rule 6 applies, as before.
        (
            "f() -> Point = Point(y: 2, x: 1) -- trailing\n",
            "f() -> Point = Point(x: 1, y: 2) -- trailing\n",
        ),
        // After the last argument, after a middle one, after `(`, on its own line: from edition
        // 0.3 a comment inside the line no longer blocks the reordering; each comment moves
        // with the argument it belongs to (ADR 0020, amendment of 2026-12-04, items 1 to 3).
        (
            "f() -> Point = Point(y: 2,\n  x: 1 -- last\n)\n",
            "f() -> Point = Point(\n  x: 1, -- last\n  y: 2)\n",
        ),
        (
            "f() -> Point = Point(y: 2, -- middle\n  x: 1)\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2 -- middle\n  )\n",
        ),
        (
            "f() -> Point = Point( -- open\n  y: 2, x: 1)\n",
            "f() -> Point = Point( -- open\n  x: 1,\n  y: 2)\n",
        ),
        (
            "f() -> Point = Point(y: 2,\n  -- own line\n  x: 1)\n",
            "f() -> Point = Point(\n  -- own line\n  x: 1,\n  y: 2)\n",
        ),
        // A call that is not a constructor keeps its order anyway.
        (
            "f() -> Int = g(q: 2,\n  p: 1) -- trailing\n",
            "f() -> Int = g(q: 2,\n  p: 1) -- trailing\n",
        ),
        // Nested: the inner constructor is on one source line and is reordered in place; the
        // outer one spans two and is printed one argument per line.
        (
            "f() -> Point = Point(y: Point(y: 1, x: 2).x,\n  x: 3) -- trailing\n",
            "f() -> Point = Point(\n  x: 3,\n  y: Point(x: 2, y: 1).x) -- trailing\n",
        ),
        // Rule 4 merges the body into the short form, the comment at its end.
        ("f() -> Int\n=\n  1 -- one\n", "f() -> Int = 1 -- one\n"),
        (
            "f() -> Point\n=\n  Point(y: 2,\n    x: 1) -- trailing\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2) -- trailing\n",
        ),
        (
            "f(k: Int) -> Int\n=\n  when k\n    is 1 ->\n      2 -- two\n    else -> 3\n",
            "f(k: Int) -> Int\n=\n  when k\n    is 1 -> 2 -- two\n    else -> 3\n",
        ),
    ];
    for edition in [KeywordSet::V0_4, KeywordSet::V0_5] {
        for (source, expected) in cases {
            assert_eq!(
                fixpoint_in(&format!("{kinds}{source}"), edition),
                format!("{kinds}{expected}"),
                "{edition:?}: {source}"
            );
        }
    }
    // Edition 0.3 joins the lines, so the reordering applies.
    assert_eq!(
        fixpoint_in(
            &format!("{kinds}f() -> Point = Point(y: 2,\n  x: 1) -- trailing\n"),
            KeywordSet::V0_3
        ),
        format!("{kinds}f() -> Point = Point(x: 1, y: 2) -- trailing\n")
    );
}

/// The canonical form of `text` in `keywords`, knowing `constructors`, after checking that it
/// parses and that formatting it again changes nothing. `text` and every file of
/// `constructors` share `interner`.
fn fixpoint_with(
    text: &str,
    keywords: KeywordSet,
    interner: &mut Interner,
    constructors: &una_fmt::Constructors,
) -> String {
    let once_text = {
        let mut db = SourceDb::new();
        let id = db.add("t.una", text.as_bytes());
        let lexed = lex_in(db.file(id), id, interner, keywords);
        let parsed = parse(&lexed, id, interner);
        assert!(
            lexed.errors.is_empty() && parsed.errors.is_empty(),
            "{text}"
        );
        una_fmt::format_with(db.file(id), &lexed, &parsed.file, interner, constructors)
    };
    let mut db = SourceDb::new();
    let id = db.add("t.una", once_text.as_bytes());
    let lexed = lex_in(db.file(id), id, interner, keywords);
    let parsed = parse(&lexed, id, interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "the canonical form does not parse:\n{once_text}"
    );
    let twice = una_fmt::format_with(db.file(id), &lexed, &parsed.file, interner, constructors);
    assert_eq!(twice, once_text, "not a fixpoint:\n{text}");
    once_text
}

/// `text`, which must parse in `keywords`, as a tree named with `interner`.
fn tree(text: &str, keywords: KeywordSet, interner: &mut Interner) -> una_syntax::ast::File {
    let mut db = SourceDb::new();
    let id = db.add("m.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, interner, keywords);
    let parsed = parse(&lexed, id, interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "{text}"
    );
    parsed.file
}

#[test]
fn a_comment_does_not_exempt_a_constructor_from_its_order_from_edition_0_3() {
    // ADR 0020, amendment of 2026-12-04, items 1 to 3 and 7: from edition 0.3 a constructor
    // out of order is reordered whatever comments its line holds; a constructor whose
    // parentheses sit on one source line is reordered in place, any other is printed one
    // argument per line, each comment with the argument it belongs to.
    let kinds = "module t\n\nkind Point\n  x: Int\n  y: Int\n\nkind Shape = Dot(at: Point, size: Int) | Blank\n\n";
    let cases = [
        // The Owner's example: the comment belongs to `y`, so the closer starts its own line.
        (
            "f() -> Point = Point(y: 2, -- a comment\n  x: 1)\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2 -- a comment\n  )\n",
        ),
        // A comment after `(` belongs to the opener.
        (
            "f() -> Point = Point( -- c\n  y: 2,\n  x: 1)\n",
            "f() -> Point = Point( -- c\n  x: 1,\n  y: 2)\n",
        ),
        // Comment lines belong to the argument after them.
        (
            "f() -> Point = Point(\n  -- the ordinate\n  y: 2,\n  -- the abscissa\n  x: 1)\n",
            "f() -> Point = Point(\n  -- the abscissa\n  x: 1,\n  -- the ordinate\n  y: 2)\n",
        ),
        // A comment line before `)` belongs to the closer.
        (
            "f() -> Point = Point(y: 2,\n  x: 1\n  -- c\n  )\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2\n  -- c\n  )\n",
        ),
        // A comment before a comma belongs to the argument before it.
        (
            "f() -> Point = Point(y: 2 -- c\n  , x: 1)\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 2 -- c\n  )\n",
        ),
        // A comment after a middle argument's comma stays after the comma.
        (
            "f() -> Point = Point(\n  y: 2,\n  x: 1 -- x\n  )\n",
            "f() -> Point = Point(\n  x: 1, -- x\n  y: 2)\n",
        ),
        // An argument whose value spans lines with a comment inside moves whole.
        (
            "f() -> Point = Point(y: 1 +\n  -- c\n  1, x: 1)\n",
            "f() -> Point = Point(\n  x: 1,\n  y: 1 +\n  -- c\n  1)\n",
        ),
        // On one source line, in place, whatever comments the logical line holds.
        (
            "f() -> List[Point] = [ -- c\n  Point(y: 2, x: 1)]\n",
            "f() -> List[Point] = [ -- c\n  Point(x: 1, y: 2)]\n",
        ),
        // Nested: each constructor is ordered, each argument with what its range holds.
        (
            "f() -> Shape = Dot(size: 1, -- size\n  at: Point(y: 2, -- inner\n    x: 1))\n",
            "f() -> Shape = Dot(\n  at: Point(\n  x: 1,\n  y: 2 -- inner\n  ),\n  size: 1 -- size\n  )\n",
        ),
        // Already in order: the source line breaks stay.
        (
            "f() -> Point = Point(x: 1, -- a comment\n  y: 2)\n",
            "f() -> Point = Point(x: 1, -- a comment\n  y: 2)\n",
        ),
        // A call that is not a constructor keeps its order.
        (
            "f() -> Int = g(q: 2, -- c\n  p: 1)\n",
            "f() -> Int = g(q: 2, -- c\n  p: 1)\n",
        ),
    ];
    for edition in [KeywordSet::V0_3, KeywordSet::V0_4, KeywordSet::V0_5] {
        for (source, expected) in cases {
            assert_eq!(
                fixpoint_in(&format!("{kinds}{source}"), edition),
                format!("{kinds}{expected}"),
                "{edition:?}: {source}"
            );
        }
    }
    // Editions 0.1 and 0.2 keep rule 6 as it was: no reordering on a line with a comment
    // inside (item 7).
    for edition in [KeywordSet::V0_1, KeywordSet::V0_2] {
        for (source, _) in cases {
            let text = format!("{kinds}{source}");
            let kept = fixpoint_in(&text, edition);
            assert!(
                kept.contains(source.lines().next().unwrap_or_default()),
                "{edition:?}: {source}\n{kept}"
            );
        }
    }
}

#[test]
fn kinds_from_outside_the_package_are_ordered_from_edition_0_3() {
    // ADR 0020, amendment of 2026-12-04, item 4: the kinds of the prelude, of a standard module
    // and of a dependency's module that a file imports, in editions 0.3 to 0.5 only.
    let prelude_text = "module prelude\n\npub kind Header\n  name: Text\n  value: Text\n\npub kind Reply\n  status: Int\n  body: Text\n";
    let dependency_text = "module point\n\npub kind Point\n  x: Int\n  y: Int\n";
    let own_text = "module shapes.pair\n\npub kind Pair\n  first: Int\n  second: Int\n";
    let source = "module t\n\nimport dep.point (Point)\nimport shapes.pair (Pair)\nimport std.host (Reply)\n\nh() -> Header = Header(value: \"v\", name: \"n\")\n\nr() -> Reply = Reply(body: \"b\", status: 200)\n\np() -> Point = Point(y: 2, x: 1)\n\nq() -> Pair = Pair(second: 2, first: 1)\n";
    let ordered = "module t\n\nimport dep.point (Point)\nimport shapes.pair (Pair)\nimport std.host (Reply)\n\nh() -> Header = Header(name: \"n\", value: \"v\")\n\nr() -> Reply = Reply(status: 200, body: \"b\")\n\np() -> Point = Point(x: 1, y: 2)\n\nq() -> Pair = Pair(first: 1, second: 2)\n";
    // Only the package's own kind is ordered in editions 0.1 and 0.2, as before.
    let stable = "module t\n\nimport dep.point (Point)\nimport shapes.pair (Pair)\nimport std.host (Reply)\n\nh() -> Header = Header(value: \"v\", name: \"n\")\n\nr() -> Reply = Reply(body: \"b\", status: 200)\n\np() -> Point = Point(y: 2, x: 1)\n\nq() -> Pair = Pair(first: 1, second: 2)\n";
    for edition in [
        KeywordSet::V0_1,
        KeywordSet::V0_2,
        KeywordSet::V0_3,
        KeywordSet::V0_4,
        KeywordSet::V0_5,
    ] {
        let mut interner = Interner::new();
        let own = tree(own_text, edition, &mut interner);
        let prelude = tree(prelude_text, edition, &mut interner);
        let dependency = tree(dependency_text, edition, &mut interner);
        let mut constructors = una_fmt::Constructors::new([&own]);
        let host = [interner.intern("std"), interner.intern("host")];
        let hidden = std::collections::BTreeSet::from([interner.intern("Reply")]);
        constructors.add_standard(edition, &prelude, &hidden, &host, []);
        let dep = interner.intern("dep");
        constructors.add_mounted(dep, [&dependency]);
        let expected = if edition >= KeywordSet::V0_3 {
            ordered
        } else {
            stable
        };
        assert_eq!(
            fixpoint_with(source, edition, &mut interner, &constructors),
            expected,
            "{edition:?}"
        );
        // A kind the prelude hides is not in scope without its import: left as written.
        let unimported = "module t\n\nr() -> Reply = Reply(body: \"b\", status: 200)\n";
        assert_eq!(
            fixpoint_with(unimported, edition, &mut interner, &constructors),
            unimported
        );
        // A kind the file declares itself wins over the prelude's of the same name.
        let shadowed = "module t\n\nkind Header\n  value: Text\n  name: Text\n\nh() -> Header = Header(value: \"v\", name: \"n\")\n";
        assert_eq!(
            fixpoint_with(shadowed, edition, &mut interner, &constructors),
            shadowed
        );
    }
}

#[test]
fn the_message_of_u7001_names_the_order_of_a_reordered_constructor() {
    // ADR 0020, amendment of 2026-12-04, item 6.
    let text = "module t\n\nkind Point\n  x: Int\n  y: Int\n\nf() -> Point = Point(y: 2, -- c\n  x: 1)\n\ng() -> Int = 1  \n";
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_5);
    let parsed = parse(&lexed, id, &interner);
    let (canonical, reordered) = una_fmt::format_reporting(
        db.file(id),
        &lexed,
        &parsed.file,
        &interner,
        &una_fmt::Constructors::default(),
    );
    assert_eq!(reordered.len(), 1);
    let messages: Vec<String> = una_fmt::differences_with(&db, id, &canonical, &reordered)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert_eq!(
        messages,
        [
            "the arguments of `Point` are not in the order of its fields: `x`, `y`",
            "trailing whitespace on line 10",
        ]
    );
}
