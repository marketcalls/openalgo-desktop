# Product requirements

What OpenAlgo Desktop promises, area by area, as the code does it today. Start
with [PRD.md](PRD.md): the product, its users, its two builds, what holds
everywhere, and the list of areas.

| Page | Use it to |
| --- | --- |
| [PRD.md](PRD.md) | Learn what the product is, and find the page of an area |
| The area pages listed there | See what one part of the app promises, its limits, and where it differs from OpenAlgo web on purpose |
| [PRD_TRACEABILITY.md](PRD_TRACEABILITY.md) | See which code owns a requirement, which scenarios cover it, and how many of those have an automated test |

The same behaviour as step-by-step examples is in [docs/bdd](../bdd/README.md).

## Requirement numbers

`FR-ORD-04` is requirement 4 of the orders page. A number is never reused: a
requirement that no longer holds is removed, and its number stays empty.

## Keeping them true

- The code and its tests decide. When a page and the code disagree, one of
  them is a defect: find out which before changing either.
- A change that alters a promise changes the requirement, its scenario and
  its test in the same commit.
- These pages say what the app does. Plans go into [roadmap.md](../roadmap.md),
  how it is built into [architecture.md](../architecture.md), and how to use it
  into the [user guide](../userguide/README.md).
- Risks accepted on purpose are listed in
  [known-residuals.md](../security/known-residuals.md), not here.
