# Performance Audit Report

**Audit Date:** 2026-12-17  
**Environment:** Windows host with Node.js `v24.15.0`, `pnpm` `9.15.9`. (`rustc`, `cargo`, `docker`, and `psql` are not installed on this host.)

## 1. Measured Results (Executed on This Host)

| Check | Measured Output | Status |
|---|---|---|
| `apps/terminal` TypeScript + Vite build | `47 modules`, JS `345.95 kB` (`109.40 kB` gzip), CSS `5.74 kB` (`1.75 kB` gzip), built in `2.32s` | Passed |
| `apps/admin` TypeScript + Vite build | `27 modules`, JS `149.57 kB` (`47.99 kB` gzip), CSS `1.69 kB` (`0.65 kB` gzip), built in `1.68s` | Passed |
| `apps/terminal/tests/terminal-contract.test.mjs` | Indicator math (`9.2966ms`), zero-UI-math check (`1.1552ms`), total `401.15ms` | Passed (2/2) |

## 2. Unmeasured Backend & Runtime Targets (Toolchain Unavailable)

Because `rustc`, `cargo`, `docker`, and `psql` are not installed on this machine, the following targets could **not** be measured at runtime and remain **unverified**:
- Internal order processing latency (`p50`, `p95`, `p99` vs target `< 10 ms`)
- Tick ingestion throughput (vs target `1,000 ticks/sec`)
- Tick-to-screen latency (vs target `< 100 ms`)
- Concurrent user load (vs target `500 concurrent users`)
- PostgreSQL / TimescaleDB query latency and CPU/memory profiles

Reproducible benchmark harness ready in [services/server/tests/perf_benchmark.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/tests/perf_benchmark.rs):
```powershell
cargo test --release -p forexpro-server --test perf_benchmark -- --ignored --nocapture
```

## 3. Code-Level Performance Findings & Applied Optimizations

1. **Per-Tick Open Position Cloning Eliminated:**
   - *Before:* `services/server/src/state.rs` called `oms.list_all_open_positions().await` on every quote tick and filtered by symbol afterwards, acquiring `positions.read()` and cloning unrelated positions.
   - *After:* Added `OrderManagementSystem::open_positions_for_symbol(&sym)` in [crates/oms/src/lib.rs](file:///c:/PROJECTS/ForexPro%20Terminal/crates/oms/src/lib.rs), filtering before cloning.
2. **Unnecessary Frontend Re-renders Reduced:**
   - *Before:* `App.tsx`, `MarketWatch.tsx`, `TradingChart.tsx`, `OrderTicket.tsx`, and `PositionsPanel.tsx` called `useTerminalStore()` without selectors, subscribing every panel to every store field (`lastSeq`, `alerts`, `prevBid`, `candles`).
   - *After:* Converted all 5 components to narrow `useShallow(...)` selectors so each panel re-renders only when its own subscribed slice changes.
3. **Database Query Efficiency & Remaining Recommendations:**
   - `services/server/src/db.rs` uses single-row parameterized inserts (`upsert_order`, `insert_execution`, `upsert_position`, `append_ledger_entry`, `insert_tick`).
   - *Recommendation (unverified until Postgres load test):* Under `>= 1,000 ticks/sec`, batch `insert_tick` writes into periodic 100–250 ms multi-row `INSERT` or `COPY` batches to avoid per-tick round-trip overhead.
