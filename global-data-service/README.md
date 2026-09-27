# Global Data Service

This is a standalone, self-hosted multi-user service for a Debian server. It
publishes a small website and a versioned JSON API over HTTPS, with PostgreSQL
as the durable database. Matrix is intentionally not part of this first
version.

It provides:

- user registration and login with Argon2id password hashing;
- 12-hour signed bearer tokens;
- owner-isolated JSON documents (`collection` + `data`), suitable as a neutral
  foundation until the actual application domain is defined;
- PostgreSQL migrations and persistent database storage;
- Traefik-managed TLS through the server's existing public reverse proxy.
  PostgreSQL remains on this service's private Docker network.

## Deploy on Debian

1. Provision Docker Engine plus the Compose plugin on the Debian host:

   ```powershell
   .\global-data-service\scripts\provision-debian-docker.ps1 -SshUser root
   ```

   A non-root user is added to the `docker` group; log out and reconnect before
   deploying. Point a public DNS `A`/`AAAA`
   record at the server. The existing Traefik proxy owns ports 80/443 and
   obtains and renews the certificate automatically.

   For the intended hostname, replace the current `taskitty.urage.net` DNS
   target with an `A` record for `95.179.186.236` (and remove its existing
   CNAME). Wait for the change to resolve publicly before the first deployment;
   otherwise Traefik's ACME certificate request will fail.
2. Run the PowerShell deployment script from this repository. It defaults to
   `95.179.186.236`, copies only this service into
   `~/taskitty-global-data-service`, generates a server-side `.env` on the
   first run, and preserves it on later deployments:

   ```powershell
   .\global-data-service\scripts\deploy-debian.ps1
   # If the server uses a non-root SSH account or a particular key:
   .\global-data-service\scripts\deploy-debian.ps1 -SshUser deploy -IdentityFile ~/.ssh/id_ed25519
   ```

   The script requires a DNS name because trusted HTTPS certificates cannot be
   issued for an IP address. It only connects when run (use `-WhatIf` to verify
   packaging without SSH), asks for the SSH user when `-SshUser` is omitted
   (press Enter to use `root`), and never prints or copies the production secrets.
   If your local PowerShell execution policy blocks scripts, use the one-off
   invocation `powershell -ExecutionPolicy Bypass -File
   .\global-data-service\scripts\deploy-debian.ps1`.
3. Check
   `curl https://taskitty.urage.net/health`.

The Compose file attaches only the `app` container to the existing external
Docker network named `traefik`. Its labels use the host's known `web-secure`
entrypoint and `default` certificate resolver. Matrix containers, databases,
and application networks are not attached to this service.

For LAN clients, use the same public domain name. Configure split DNS (your
router/DNS server resolves it to the Debian server's LAN IP) or ensure router
hairpin NAT works. This preserves a valid public TLS certificate; exposing a
second plaintext LAN endpoint would weaken the service and is deliberately not
configured.

## API quick start

```sh
curl -X POST https://taskitty.urage.net/v1/auth/register \
  -H 'content-type: application/json' \
  -d '{"email":"me@example.com","password":"a-long-unique-password"}'

curl -X POST https://taskitty.urage.net/v1/documents \
  -H 'authorization: Bearer YOUR_TOKEN' -H 'content-type: application/json' \
  -d '{"collection":"notes","data":{"title":"First note"}}'
```

The first registered account is still a `member`; administrator promotion and
domain-specific authorization intentionally wait for a defined product model.
Do not use the generic JSON-document API as a substitute for an audited
database design once the application data and sharing rules are known.
