# pyne-rust

pyne-rust project

<!-- oo:readme:begin -->
## OpenOrchestrate

This repository uses a six-seat OpenCode team: Chief, Ops, Checker, two
Specialists, and Misc. The team is configured in `.oo/`.

| File                | Purpose                                  |
| ------------------- | ---------------------------------------- |
| `.oo/board.md`      | The work queue.                          |
| `.oo/playbook.md`   | Operating rules and gates.               |
| `okf/index.md`      | The knowledge bundle.                    |
| `GLOSSARY.md`       | Shared vocabulary for humans and seats.  |
| `scripts/verify.sh` | Format, lint, typecheck, OKF, and tests. |

## Development

```sh
./scripts/verify.sh
```

The pre-commit hook runs format, lint, typecheck, and OKF validation. The
pre-push hook adds the test suite. Run everything manually with:

```sh
./scripts/verify.sh
```
<!-- oo:readme:end -->

## License

pyne-rust is dual-licensed: AGPL-3.0-or-later for open source (see
[`LICENSE`](LICENSE)) and a commercial license for proprietary embedding (see
[`LICENSING.md`](LICENSING.md)).
