- **`min`, `max`, `sort` and the comparisons of generic code skip the conversion to big integers for small operands** (#3526): when both integers are held in the word itself, from `-2^62` to `2^62 - 1`, the native runtime compares the words, whose order is that of the integers; the range test of a fixed-width type reads such a word directly too. Larger integers keep the earlier path. Results, checks and faults are unchanged.
editions: none
kind: none
