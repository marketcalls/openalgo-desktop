# Math reference vectors

Copied unchanged from OpenAlgo web `evals/math/data/` at 4159437fd9 (the
reference data of web openalgo#2719, written there by `python -m
evals.math.vectors` from a 60-digit reference, not from the code under test).
Only the data is carried over: the web's Python eval framework, baselines and
thresholds are not.

| File | Read by |
| --- | --- |
| `black76.json`, `norm_cdf.json`, `parity.json`, `chain_forward.json`, `option_chain.json` | `src/analytics/reference_vectors_tests.rs` |
| `expiry_close.json` | `src/services/options_service/expiry_tests.rs` |

`chain_forward.json` is not `../parity_forward/vectors.json`: those are the
hand-written cases the server and the browser share; these are chains priced
by the Black-76 reference. Copy a newer web version over these files when the
web regenerates them.
