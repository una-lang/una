- **Edition 0.3 and later: a join's function-type obligations are proven at each branch** (#2766, ADR 0103 amendment of 2026-12-20; a change of the edition `0.3`, `0.4` and `0.5` previews; kind: moved error, U5001). A U5001 at a nested position of a join, at a function type's parameter or result included, moves from the join to the failing branch, or to the argument of a generic call inside it. Editions 0.1 and 0.2 are unchanged.
editions: 0.3, 0.4, 0.5
kind: stricter
