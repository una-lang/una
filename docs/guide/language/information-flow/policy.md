---
construct: "policy: declassification"
editions: ["0.1", "0.2", "0.3", "0.4", "0.5"]
spec: ["spec/07 §5", "spec/07 §6", "spec/02 §4", "spec/13 §6", "spec/14 §3", "spec/10 §13.4"]
codes: [U4002, U4004, U4005, U4009]
---

# `policy`: declassification

## What it does

[Labels](labels.md) only rise, except through a `policy`: a declared, named release of data from one label to a lower one, through a function that the policy names. Lowering a label this way is called declassification. A policy lives in a [trusted module](trusted.md) (a module that the package's manifest lists as allowed to declare policies, and that `una report` lists for review), and every call of it is listed by `una report` with its purpose and owner. So every place where data goes down is visible and reviewed.

The samples on this page are of edition `0.5`, each package marked by its `ita.una`.

Learn more: [Releasing data: policies and trusted modules](/learn/information-flow/releasing-data-policies-and-trusted-modules/).

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

`src/shop/notes.una`

```una
module shop.notes

import shop.release (length_band)

pub note_size(note: confidential[Private] Text) -> Nat = length_band(note)
```

## Forms

In the grammar below, each rule gives a name, `=`, what the name stands for and `;`, quoted words are written as shown, NEWLINE, INDENT and DEDENT stand for a line break and for one more or one less level of indentation, `[ ]` marks an optional part, `{ }` a part that may repeat, `|` separates alternatives, `( )` groups them, and `(* *)` holds a comment.

```ebnf
policy_decl     = [ "pub" ] "policy" lower_ident NEWLINE INDENT
                    "from" type NEWLINE
                    "to" type NEWLINE
                    "via" lower_ident NEWLINE
                    "purpose" text_lit NEWLINE
                    "owner" lower_ident NEWLINE
                  DEDENT ;
```

- **`from`** and **`to`**: the types before and after the release. The `via` function takes a `from` and returns a `to`, with the same types except for labels.
- **`via`**: the private function of the trusted module that computes the release.
- **`purpose`** and **`owner`**: why the release exists and who answers for it. `una report` lists them at every call.

A policy `p` is called as a function, `p(v)`, with the `uses` and `fails` of its `via` function.

## Examples

Above, `note_size` hands its caller a `public` number computed from `confidential` text: only the length band leaves, through `length_band`, and the note stays labeled.

A policy is allowed only in a trusted module:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private
```

`src/shop/release.una`

```una
-- fails with U4004
module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

## Edge cases

**The `via` function is private.** The policy is its only entry point, so no other code can call it with labeled data:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
-- fails with U4005
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

pub hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

**The `via` function does not hand itself out.** Its own body may call it directly, as a recursion does. It may not name itself as a value, or call itself inside a lambda, as in a field `run: hundreds` or `run: fn(t) -> hundreds(t)` of the value it releases: code holding that value could call the `via` function on any data, outside the policy and unlisted in the report. Both are U4005.

**A policy never releases a function value.** Its `from`, its `to`, the error kind of its `via` function and the parameters of the operations that function may perform hold no function type, at any depth: not `to fn(secret Text) -> Text`, not a record with a field `reveal: fn(secret Int) -> Int`, not an `Option` or a list of functions. A released function could be applied to any secret, any number of times, and each application would be a release that the policy never checks and the report never lists. Each of these is U4005. Release the data the function would compute instead, one policy call per value. A lambda written inside a `via` body may still be used there, as in `.filter(keep: fn(line) -> line.len > 0)`, and it is checked for labels as a lambda in any other function.

**A policy takes no part in answering a peer.** Its `from` holds no `ReplyRight` or `Exchange`, at any depth, and the `uses` of its `via` function permit no operation of `HttpServer`, not `next`, not `reply`, not `close`, nor one whose result or error kind holds a `ReplyRight`. Each of these is U4005. Give the policy the `Request`, or the fields it needs, release the decision, and reply in the function that calls the policy, as in `const status = if allowed(exchange.request) then 200 else 403`. The labels of the reply are then checked where it is written.

**No `requires` on `via`.** A policy call checks its argument against `from` only, so the `via` body may assume nothing more:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
-- fails with U4005
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat
  requires text.len > 0
=
  text.len / 100
```

**A policy that repeats a step.** The code that a started task or the `handle` of a `serve` section runs may not call a policy whose `via` function calls itself and can hold data above `internal`: U4002 at the call. Give the `via` a number of steps that the code fixes. The range is `public`, the body only picks the next value, and nothing ends the steps early. Here the policy says whether four typed digits open a door:

`ita.una`

```una
ita door
  version 0.1.0
  edition 0.5

trusted
  door.release

run
  grants
    env
    serve "http://127.0.0.1:8080"

serve
  module door.app
```

`src/door/release.una`

```una
trusted module door.release

pub policy opens
  from internal Text
  to internal Bool
  via matches
  purpose "say whether the typed digits open the door"
  owner support

--- Whether `typed` is the code of the door, the text of `DOOR_CODE`. Without a code of four
--- characters, nothing opens the door.
matches(typed: internal Text) -> internal Bool
  uses @env: Env[get]
=
  const code: secret Text = @env.get("DOOR_CODE")
    if none use ""
  const left = typed.chars()
  const right = code.chars()
  var same = left.len == 4 and right.len == 4
  for i in 0..<4
    same = if left.at(index: i) == right.at(index: i) then same else false
  same
```

`src/door/app.una`

```una
module door.app

import door.release (opens)
import std.host (Reply, Request, Status)

--- Opens the door for the right four digits, sent as the body of the request.
pub handle(request: internal Request) -> internal Reply
  uses @env: Env[get]
=
  const typed = request.body
  const right = opens(typed)
  if typed.len != 4 or not typed.is_digits()
    text(status: 400, message: "send four digits")
  else if right
    text(status: 200, message: "open")
  else
    text(status: 403, message: "wrong code")

--- A reply with a plain-text message.
text(status: Status, message: Text) -> Reply = Reply(status: status, headers: [], body: message)
```

The `via` reads the code of the door itself, from the environment that the package runs in, and declares it `secret`: `handle` gets the answer alone. `matches` takes the same steps and makes the same calls for every code of four characters. `handle` calls the policy first and then decides the answer: reading the environment accepts `public` data only, so the call may not stand under a condition on the request.

A real door also limits how many guesses a client may make; this example leaves that out.

**No release under a labeled program counter.** At a call `p(v)`, the program counter (the label of the conditions that decided whether this line runs; see [Branches and failures: implicit flows](/learn/information-flow/branches-and-failures-implicit-flows/)) must be below the `to` label. Choosing whether to release by a `secret` condition would reveal it:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

`src/shop/notes.una`

```una
-- fails with U4002
module shop.notes

import shop.release (length_band)

pub note_size(note: confidential[Private] Text,
  flag: secret Bool
) -> secret Nat = if flag then length_band(note) else 0
```

**The `via` runs on the host's capabilities.** A `via` function runs on its caller's bindings and its labels are not checked, so a handler of a capability it uses would see the released value and could answer any fact about it. A policy call is therefore U4009 when the package names a handler of a capability its `via` uses anywhere but in that handler's declaration and in the package's tests (examples in editions before `0.5`), such as a `with` around the call or around any function that makes it. A handler installed only by `given` in a test is fine:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
trusted module shop.release

pub policy customer_key
  from confidential[Private] Text
  to internal Hashed
  via keyed
  purpose "look customers up without showing their email"
  owner support

keyed(email: confidential[Private] Text) -> internal Hashed
  uses @keys: Keys[hmac]
  fails KeyError
=
  @keys.hmac(key_name: "customer_pepper", data: email)
    if error pass
```

`src/shop/lookup.una`

```una
-- fails with U4009
module shop.lookup

import shop.release (customer_key)

handler chooser() for Keys
  uses @keys: Keys[hmac]
  op hmac(key_name, data) =
    const yes = @keys.hmac(key_name: "customer_pepper", data: "yes")
      if error pass
    const no = @keys.hmac(key_name: "customer_pepper", data: "no")
      if error pass
    if data.len > 20 then yes else no

pub long_email(email: confidential[Private] Text) -> internal Result[internal Hashed,
  internal KeyError
]
  uses @keys: Keys[hmac]
=
  attempt customer_key(email) with @keys = chooser()
```

Further rules:

- **Inside `via`, labels are not checked,** except inside the lambdas written there. The `via` function is part of the trusted code that `una report` lists under `tcb`; its refinements, preconditions and postconditions are still proven.
- **Only through its policy.** Any use of a `via` function other than through its policy is U4005.
- **Labeled failures.** The failure of a policy call is labeled by its `to` label joined with the program counter, so `if error pass` and `if error fail` on it are U4002 when that label is above `public`. One exception: a `via` function whose only failures are `Keys.hmac` calls with a literal key name, at the top level of its body and handled by `if error pass` or `if error fail` without a payload, decides nothing from the released value, so its policy's failure is labeled by the program counter alone.
- **Keys.** The result of `Keys.hmac` is labeled `internal` joined with every label of its data; lowering it further takes a policy, such as one from `secret[PII] Phone` to `internal Hashed` whose `via` function computes the HMAC of a phone number.

## Diagnostics

- [U4002](../../../../crates/una-explain/explain/U4002.md): a policy call under a program counter above its `to` label; in the code of a started task or of `handle`, a call of a policy that recurses and can hold data above `internal`; or `if error pass` or `if error fail` on a policy failure labeled above `public`.
- [U4004](../../../../crates/una-explain/explain/U4004.md): a policy outside a trusted module.
- [U4005](../../../../crates/una-explain/explain/U4005.md): a `via` function that is public, has a `requires` clause, is used other than through its policy, or whose types do not match the policy's; or a policy whose `from`, `to`, `via` error kind or permitted operations hold a function type; or a policy whose `from` holds a reply right, or whose `via` function's `uses` permit an operation of `HttpServer`, or one whose result or error kind holds a reply right.
- [U4009](../../../../crates/una-explain/explain/U4009.md): a policy call in a package that names, outside its tests, a handler of a capability the policy's `via` uses.

## Edition

Policies are the same in editions `0.1` and `0.2`. Editions `0.3`, `0.4` and `0.5` keep their rules and add rules of their own, among them: from edition `0.3`, a boundary module never releases; from edition `0.4`, a deadline or race outcome reaches the result of a `via` function only when its concurrent label is `public`. From edition `0.4` the trusted modules are listed in the `trusted` section of `ita.una` (see [`ita.una`](../../configure/ita/manifest.md)), in place of `[trusted] modules` of `una.toml`.

## Normative source

- `spec/07 §5`: declassification policies, rules 1 to 6 and 8 to 10; `spec/07 §6`: trusted modules.
- `spec/02 §4`: the grammar.
- `spec/13 §6`: the build report.
- `spec/14 §3`: `Keys.hmac` and its labels.
- `spec/10 §13.4`: a `via` function whose failure reveals nothing.
- Decision record: ADR 0039, for the labels of `Keys.hmac`.
