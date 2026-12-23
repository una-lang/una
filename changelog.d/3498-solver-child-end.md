- **A solver child that ends before its handshake says how it ended** (#3498, lane S): the U5003 "the solver child is not this `una`: no handshake" now names the child's exit status, or the signal that ended it by number and name, and shows the first line of its standard error, at most 256 characters with control characters escaped. A missing handshake is still an error and never a proof, with no retry and the same 10 second window.
editions: none
kind: none
