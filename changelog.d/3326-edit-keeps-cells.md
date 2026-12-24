- **Editing a field of a record in place no longer frees and allocates the storage of its fields** (#3326, ADR 0107 rule 3). When nothing else holds a record, native code rebuilds it in the same object, which now keeps that storage as well. A variant rebuilt as the same variant keeps it too; a change to another variant takes storage for that variant's fields alone. Results, reference counts and checks are unchanged.
editions: none
kind: none
