# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem. Report it privately
through GitHub's "Report a vulnerability" button on the Security tab of this
repository, or by email to mail@sysout.ch.

Include what you found, how to reproduce it, and what an attacker could do with
it. You can expect a first answer within a week. Fixes are credited unless you
prefer otherwise.

## Supported versions

Taskitty is in alpha. Only the latest commit on `main` receives security fixes.

## Scope

This covers the desktop app, the local API and its paired-device listener, the
CLI, and the helper tools in this repository. The local API binds to loopback
and needs its bearer token; paired devices use a separate listener and token.

