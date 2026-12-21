# Releasing word0

word0 ships **versioned releases** with a published Docker image and Helm chart,
tracking the WordCraft engine it embeds.

## Versioning — track WordCraft's minor line

word0 uses semver `vMAJOR.MINOR.PATCH`, where **`MAJOR.MINOR` matches the WordCraft
engine minor line word0 currently pins**, and **`PATCH` increments for word0's own
changes**:

- word0 pins the WordCraft engine (`forkable-co/wordcraft`) at an exact rev. While
  that pin is on WordCraft `0.21.x`, word0 releases are `v0.21.z`.
- Shipping word0 changes against the same engine → bump `PATCH` (`v0.21.0` →
  `v0.21.1`).
- Adopting a new WordCraft minor (its own rev-bump PR, per `versioning.md`) → move
  word0 to that minor and reset patch (`v0.21.3` → `v0.22.0`).

Each release records the exact pinned WordCraft rev (it's in `Cargo.toml` /
`Cargo.lock` at the tagged commit; call it out in the release notes).

## Cutting a release (maintainers)

Releasing/tagging is irreversible — do it deliberately, from green `main`.

1. Ensure `main` is green and the pinned WordCraft rev is the one you intend to
   ship (bump it first in its own PR if needed).
2. Tag and push:
   ```bash
   git tag v0.21.0        # MAJOR.MINOR = pinned WordCraft minor
   git push origin v0.21.0
   ```
3. The `release` workflow then:
   - builds and pushes the image `ghcr.io/forkable-co/word0:0.21.0` (+ `:latest`);
   - packages and pushes the Helm chart to `oci://ghcr.io/forkable-co/charts/word0`
     at the same version;
   - creates the GitHub release with auto-generated notes and the chart `.tgz`.

A PR that changes the `Dockerfile` or `charts/` builds the image (without pushing)
and lints/packages the chart, so packaging breakage is caught before a tag.

## Deploying a release

```bash
helm install word0 oci://ghcr.io/forkable-co/charts/word0 --version 0.21.0 \
  --set postgresql.superuserPassword=<pick-one> \
  --set postgresql.appPassword=<pick-one>
# production: use a managed DB instead of the bundled Postgres —
#   --set postgresql.enabled=false --set externalDatabase.url=postgres://word0_app:...@host/word0
```

The bundled Postgres creates a **NOSUPERUSER** `word0_app` role that word0 connects
as, so RLS (tenant isolation) is enforced; an external DB URL must likewise point
at a NOSUPERUSER role. Keep `replicaCount: 1` until a shared session store lands
(sessions are in-memory per pod).

## Not yet

- Nightly pre-releases (WordCraft publishes them; word0 does stable only for now).
- Multi-arch images (amd64 only today).
