- **A list that is updated in place takes fewer steps in the native runtime** (#3527): `set` reads a small index from the word itself, as `at` does, and makes its three tests and its write under one borrow of the runtime's heap instead of three; adding an item to a list, a record or a closure borrows it once instead of twice. Results, checks, faults and the order in which objects are freed are unchanged.
editions: none
kind: none
