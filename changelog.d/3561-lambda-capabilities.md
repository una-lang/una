- **A call of a lambda or of a handler's operation, and the start of a task, load only the capabilities the body reads** (#3561, `spec/11 §4`). In native code the entry loaded every capability that the closure or the handler's instance holds. It still holds all of them (E-Lam), and a body that makes a lambda or a task loads them all, to pass them on. Results, failures, traces and checks are unchanged.
editions: none
kind: none
