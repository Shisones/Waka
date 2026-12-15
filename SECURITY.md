# Security Policy

## Supported Versions

Security fixes are applied to the latest release on `master`.

## Reporting a Vulnerability

Waka runs libalpm transactions with root privileges. Do not open a public issue
for security bugs.

Report vulnerabilities privately by emailing `shisones745@proton.me` or opening a
private security advisory on GitHub (`Security` -> `Advisories` -> `Report a
vulnerability`).

Include:

- Affected version (`waka --version`)
- Reproduction steps or proof of concept
- Impact assessment (privilege escalation, signature verification bypass,
  arbitrary file write, terminal injection, etc.)
