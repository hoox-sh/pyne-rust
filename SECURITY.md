# Security Policy

## Reporting a vulnerability

Do **not** open a public issue for a security problem.

Report it privately through GitHub's private vulnerability reporting:

<https://github.com/hoox-sh/pyne-rust/security/advisories/new>

Include:

- the affected version or commit,
- a minimal reproduction,
- the impact (what an attacker can read, change, or execute),
- any suggested fix.

Please give the maintainers time to respond and to prepare a fix before any
public disclosure.

## Supported versions

pyne-rust is pre-release software (`0.1.0`). Security fixes are made on the
latest commit of the `main` branch only. There are no maintained release
branches and no backports yet.

| Version                | Supported |
| ---------------------- | --------- |
| `main` (latest commit) | Yes       |
| `0.1.0`                | Yes, only as the current `main` |
| older commits          | No        |

## Secrets

Never commit API keys, tokens, or credentials. Use environment variables.
The repository's `oo doctor` command scans generated files for common key
patterns, and `scripts/verify.sh` runs the project gates before a commit.

## Gates

The team stops and asks before anything irreversible:

- Ask first before spending money or buying anything.
- Ask first before changing permissions or logins.
- Ask first before running database migrations or destructive commands.
- Ask first before deploying to production.
- Ask first before deleting data.
- Ask first before messaging people outside my team.

When rules conflict, Ask-first wins.

## Scope

The compiled (`jit`) backend is for trusted, first-party or out-of-process
scripts only; it is not a sandbox for arbitrary untrusted input. Reports that
assume sandboxing of untrusted Pine Script are out of scope. See the trust
model in `GLOSSARY.md` and `docs/port/phase8c-security-review.md`.
