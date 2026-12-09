# Publication

`CI` is the sole publisher. It uses the shared tested-revision pipeline at
`2ff75bbc66cc08064a55b97dd693ef60f4d9b95d`. PRs validate without publishing secrets. Main and the daily schedule
prepare signed versions through the repository-scoped release App. Every test,
artifact, tag and registry operation uses the prepared revision.

Do not bump/tag/publish through the displaced dependency-only workflows. Resume
an interrupted release with the CI workflow dispatch. Existing source tags and
published archives are immutable. The GitHub draft becomes public only after
registry identity and extracted published-package tests pass.

## Release policy

Automated releases are always patch releases, features and breaking changes
included: release planning and preparation both use `release-bump: patch`,
which caps each releasable change at a patch, so releases publish
automatically without a release-approval review. Keep breaking-change markers
accurate. Whether a minor or major release is needed is a manual decision the
owner makes; automation and agents never make or request it.
