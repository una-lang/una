- **A built-in loop looks up the code of its function once, before the first element** (#3561). In native code `map`, `filter`, `first_where` and `fold` of a list, and `map`, `zip_map`, `update` and `fold` of a dense value, looked it up and checked it again at every element. The check is the same, of the function's kind and number of parameters, with the same stop at the same place, and a loop over no element still looks up and checks nothing. Results, failures, traces and their order are unchanged.
editions: none
kind: none
