# Guide 17: read PRIM's plain `ServiceStatus`

Written 2026-12-05, 2 tests approved by Rémy. Replayed on a copy of the
project at `e4261ae`: the two tests fail as described in step 2, then pass
after step 3 (196 library tests, `cargo clippy --all-targets -- -D
warnings` and `cargo fmt --check` clean).

## Why

On 2026-12-04 the panel showed the wrench in the Rungis block from 20:48,
where it should have shown the moon (end of service). The Pi's journal:

```text
20:43 warning: PRIM rungis: unexpected answer: invalid type: string "afterLastJourney", expected struct Wrapped at line 1 column 566
20:48 Rungis: bus data unavailable (wrench)
20:53 warning: PRIM antony: unexpected answer: invalid type: string "afterLastJourney", expected struct Wrapped at line 1 column 6528
```

PRIM now sends the service status of a `ServiceException` as a plain
string, where the October answers (and our fixtures) wrapped it like every
other SIRI value:

| Field | October 2026 | Now |
|---|---|---|
| `ServiceStatus` | `{"value": "afterLastJourney"}` | `"afterLastJourney"` |

`parse` rejects the whole answer, the poll counts as failed, and after two
polls the block shows the wrench. It happens every evening after the last
bus and every morning before the first one, in both directions.

Only `ServiceStatus` changed. The fields of an answer come in alphabetical
order, and everything before `ServiceStatus` was read without error:
`LineRef` of the same exception (still wrapped) and, for Antony, the
departures (`MonitoredStopVisit`).

## Behaviour

- `ServiceStatus` is read in both forms, wrapped or plain.
- Every other field keeps the wrapped form only: we do not widen what PRIM
  did not change.
- Nothing else moves: selection, `next`, `block`, the wrench after two
  failed polls.

## Code

| File | Change | New tests |
|---|---|---|
| `tests/fixtures/prim/rungis-20261013-2040-plain-status.json` | new fixture, derived from `rungis-20261013-2040.json` | — |
| `src/departures.rs` | `WrappedOrPlain`, used by `ServiceException::service_status` | 2 |

The fixture is **derived**, not captured: PRIM only sends a
`ServiceException` outside service hours. Replace it with a real evening
answer (`bus-log` after 20:35) when one is at hand; the two tests must pass
unchanged.

The existing tests on the wrapped form stay as they are: they check that the
old form is still read, should PRIM send it again or mix both.

## 1. The fixture

Copy the evening fixture:

```sh
cp tests/fixtures/prim/rungis-20261013-2040.json tests/fixtures/prim/rungis-20261013-2040-plain-status.json
```

In the copy, replace these three lines (lines 25–27):

```json
              "ServiceStatus": {
                "value": "afterLastJourney"
              },
```

with this one:

```json
              "ServiceStatus": "afterLastJourney",
```

Check: the only difference between the two files is that line.

```sh
diff tests/fixtures/prim/rungis-20261013-2040.json tests/fixtures/prim/rungis-20261013-2040-plain-status.json
```

## 2. Tests first (red)

In `src/departures.rs`, in `mod tests`, after the `RUNGIS_EVENING`
constant, add:

```rust
    // Derived from RUNGIS_EVENING: `ServiceStatus` as a plain string, the
    // form PRIM sends since late 2026 (guide 17).
    const RUNGIS_EVENING_PLAIN: &str =
        include_str!("../tests/fixtures/prim/rungis-20261013-2040-plain-status.json");
```

Before `fn unexpected_body_is_an_error`, add:

```rust
    #[test]
    fn plain_service_status_is_read() {
        let answer = parse(RUNGIS_EVENING_PLAIN, Direction::Rungis).unwrap();
        assert!(answer.departures.is_empty());
        assert_eq!(
            answer.statuses,
            [(LINE_319.to_string(), ServiceStatus::AfterLastJourney)]
        );
    }

```

Before `fn two_failed_polls_give_the_wrench`, add:

```rust
    #[test]
    fn plain_service_status_gives_the_moon() {
        let answer = parse(RUNGIS_EVENING_PLAIN, Direction::Rungis).unwrap();
        assert_eq!(block(&answer, 0, at("2026-10-13T18:40:00Z")), Block::Moon);
    }

```

(18:40 UTC is 20:40 in Paris, after the last 319.)

```sh
cargo test --lib departures
```

Expected: the two new tests fail with the error seen on the Pi,
`invalid type: string "afterLastJourney", expected struct Wrapped at line
25 column 49`; the 24 others pass.

## 3. Read both forms (green)

In `src/departures.rs`, after `struct Wrapped<T>`, add:

```rust

/// A value PRIM sends either wrapped like the others or as is: since late
/// 2026, `ServiceStatus` comes as a plain string (guide 17).
#[derive(Deserialize)]
#[serde(untagged)]
enum WrappedOrPlain<T> {
    Wrapped(Wrapped<T>),
    Plain(T),
}

impl<T> WrappedOrPlain<T> {
    fn value(self) -> T {
        match self {
            WrappedOrPlain::Wrapped(wrapped) => wrapped.value,
            WrappedOrPlain::Plain(value) => value,
        }
    }
}
```

`untagged` tries each variant in order: first `{"value": …}`, then the
value itself.

In `struct ServiceException`, replace:

```rust
    service_status: Wrapped<String>,
```

with:

```rust
    service_status: WrappedOrPlain<String>,
```

In `parse`, replace:

```rust
            let status = match exception.service_status.value.as_str() {
```

with:

```rust
            let status = match exception.service_status.value().as_str() {
```

Then:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Expected: everything passes.

## 4. Deploy

```sh
make deploy
```

Check the same evening, after 20:40: the Rungis block shows the moon, and
`make logs` has no `unexpected answer` warning. Same check in the morning
before the first bus (about 05:00).

## Note for guide 15

Guide 15 (step 4) moves the PRIM format to `adapters/prim.rs` and quotes
`ServiceException` with `service_status: Wrapped<String>`. Once this guide
is applied, carry `WrappedOrPlain` along: guide 15 needs updating before
it is replayed.
