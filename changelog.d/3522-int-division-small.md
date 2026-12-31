- **`Int` division and `mod` of small operands skip the conversion to big integers** (#3522): when both operands are held in the word itself, from `-2^62` to `2^62 - 1`, the native runtime divides the machine words directly. Before, it made two big integers, divided them and converted the result back, which allocated nothing for such operands either. Larger operands, and `-2^62 / -1`, keep the earlier path. Results, checks and faults are unchanged.
editions: none
kind: none
