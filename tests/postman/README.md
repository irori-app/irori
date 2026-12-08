# Postman Runtime Releases Simulation

This directory contains the Postman contract, mock configuration, and simulation suite used by the ignored `simulated_macos_releases` integration test in [`crates/runtime/src/manager.rs`](../../crates/runtime/src/manager.rs). The captured GitHub release contract retains only fields consumed by Irori and never pushes or deploys data externally.

## Running Locally

Start the local mock server from the repository root:

```sh
postman simulation run tests/postman/simulations/runtime-releases.sim.yaml --port 4900 --output ndjson
```

Once the simulator prints its `listening` event, run the ignored test against the bound port in a second terminal:

```sh
IRORI_RELEASE_TEST_URL=http://127.0.0.1:4900 cargo test -p irori-runtime simulated_macos_releases -- --ignored
```

## What the Simulation Verifies

- Executes the production HTTP request and release asset parser across all three macOS runtime sources (`/repos/.../releases?per_page=1`).
- Confirms HTTP `429` responses surface cleanly as errors instead of corrupting state.
- Returns HTTP `501` on unmodeled routes so missing mock routes cannot masquerade as GitHub `404` responses.
- Leaves user configuration, accounts, and installed runtimes untouched; stop the simulator with `Ctrl+C`.
