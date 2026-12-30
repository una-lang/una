- **Releasing a value allocates no work list unless an object with children is freed** (#3519): the native runtime made the list of values still to release at every release, also when a reference was left or the value held no other. It now makes it only when a freed object holds other values, small integers included. The order in which objects are freed, results and checks are unchanged.
editions: none
kind: none
