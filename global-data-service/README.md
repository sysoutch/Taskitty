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
- PostgreSQL migrations, persistent database storage, and Caddy-managed TLS;
- a Compose deployment that exposes only Caddy publicly. PostgreSQL remains on
  Docker's private network.

## Deploy on Debian

1. Install Docker Engine plus the Compose plugin, clone this repository on the
   server, then enter this directory.
2. Point a public DNS `A`/`AAAA` record at the server, and allow TCP 80 and 443
   through the host and router firewall. Caddy obtains and renews the TLS
   certificate automatically.
3. Copy `.env.example` to `.env`. Set `APP_DOMAIN` to the domain, create a
   unique `POSTGRES_PASSWORD`, and generate `JWT_SECRET` with
   `openssl rand -base64 48`. Set `DATABASE_URL` to use that same database
   password. Set `ALLOWED_ORIGINS` to `https://your-domain`.
4. Start it with `docker compose up -d --build`, then check
   `curl https://your-domain/health`.

For LAN clients, use the same public domain name. Configure split DNS (your
router/DNS server resolves it to the Debian server's LAN IP) or ensure router
hairpin NAT works. This preserves a valid public TLS certificate; exposing a
second plaintext LAN endpoint would weaken the service and is deliberately not
configured.

## API quick start

```sh
curl -X POST https://your-domain/v1/auth/register \
  -H 'content-type: application/json' \
  -d '{"email":"me@example.com","password":"a-long-unique-password"}'

curl -X POST https://your-domain/v1/documents \
  -H 'authorization: Bearer YOUR_TOKEN' -H 'content-type: application/json' \
  -d '{"collection":"notes","data":{"title":"First note"}}'
```

The first registered account is still a `member`; administrator promotion and
domain-specific authorization intentionally wait for a defined product model.
Do not use the generic JSON-document API as a substitute for an audited
database design once the application data and sharing rules are known.
