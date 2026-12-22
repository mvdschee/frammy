# Security

## Reporting a vulnerability

Please do not open a public issue for security problems. Use GitHub's private vulnerability reporting instead:

https://github.com/mvdschee/frammy/security/advisories/new

Include a description of the issue, steps to reproduce, the affected version or image tag, and the impact you can see.

## Scope

Reports about the code in this repository are in scope. Issues in third-party model providers, your reverse proxy, or your hosting provider are not.

## Notes

- Provider API keys are encrypted at rest, stored per account, and never returned by the API.
- The database is encrypted with SQLCipher. Its keyfile lives next to it in the data directory, so protect that directory with filesystem permissions and backups.
- Never include real user data, API keys or conversation content in a report. Use synthetic examples that convey the same problem.
