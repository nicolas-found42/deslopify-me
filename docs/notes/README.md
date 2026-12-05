# Design notes

These notes record why deslopify-me works the way it does: the measurements, the policy decisions and the history behind them. They are not the documentation of current behaviour. The [docs site](../index.md) is: where a note and the site disagree, the site is right.

| note | what it records |
|---|---|
| [studio-accessibility.md](studio-accessibility.md) | sources, criteria and verification boundaries for the desktop accessibility audit |
| [jev-development-review.md](jev-development-review.md) | reproducible TypeSafe cookbook probes and evidence checks for contributor reviews |
| [rust-port.md](rust-port.md) | Rust build, reference revision, and behavioral comparison coverage |
| [acceptance-policy.md](acceptance-policy.md) | the mandatory acceptance contract and why a mean cannot approve a result |
| [academic-safety.md](academic-safety.md) | meaning preservation in both profiles, and its limits |
| [incomplete-runs.md](incomplete-runs.md) | why runs end INCOMPLETE, with measured causes and a ranked plan of fixes |
| [parameter-selection.md](parameter-selection.md) | how the 31 parameters were chosen, the floors, and each diagnosis round |
| [parameters/README.md](parameters/README.md) | how each parameter is asked, with the evidence for each design choice |
| [calibration.md](calibration.md) | the calibration data contract and what its report measures |
| [evaluation-data.md](evaluation-data.md) | the downloaded corpora, their licences and provenance |
| [external-resources.md](external-resources.md) | a survey of outside tools, rule sets and datasets |
| [reference-corpus.md](reference-corpus.md) | original diagnostic fixtures, offline selection, and project dispositions |
| [reference-implementation-plan.md](reference-implementation-plan.md) | the fixes and experiments planned from the 14 reference projects |
| [Frozen reference baseline](reference-baseline/README.md) | baseline observations, prompts and rebuild recipe |
| [reference-study.md](reference-study.md) | the blinded comparison, offline scorecard and proposed budget |
| [repository-organization.md](repository-organization.md) | the Rust source layout, release entry points and development checks |
| [research-and-policy.md](research-and-policy.md) | the research behind the policy, with primary sources |
| [historical-benchmarks.md](historical-benchmarks.md) | benchmark claims from an older snapshot, kept as history |

`parameters/` also keeps pages about the pre-mandatory scorer (rubric 2.0 and older). They describe behaviour that no longer exists.
