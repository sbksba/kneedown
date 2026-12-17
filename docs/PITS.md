# Pits: reaching the riders' phones

The pit board and pit sharing need one thing: a Kneedown server that the riders' phones can reach over **HTTPS**. Phones on 4G cannot reach a laptop in the paddock directly, and browsers only give a page the phone's GPS on HTTPS. There are two ways to get there.

| | Hosted server | Laptop at the track |
|---|---|---|
| What runs where | Kneedown on a small server (VPS) with your domain | Kneedown on the pits' laptop, behind an HTTPS tunnel |
| Address | Fixed, e.g. `https://pits.example.org` | Cloudflare quick tunnel: new on every start. Tailscale Funnel: fixed |
| Needs | A VPS (a few euros a month), a domain name | The laptop on a mobile hotspot or the circuit's Wi-Fi |
| Riders' data | On your server | On the laptop |
| Start | Once: `docker compose up -d` | Each track day: `deploy/trackside.sh` |

In both cases the pit board's QR code uses `PUBLIC_URL`, the address phones reach, and the screen in the pits warns when it can only be reached from the laptop itself.

## Hosted server (VPS + domain + automatic HTTPS)

Files: [`deploy/vps/`](../deploy/vps/) — `compose.yaml` (Kneedown from `ghcr.io/sbksba/kneedown` and Caddy in front), `Caddyfile`, `.env.example`.

1. Rent a small Linux server (1 vCPU, 1 GB RAM is plenty) and install Docker, or Podman with `podman-compose`.
2. At your DNS provider, point a name (e.g. `pits.example.org`) at the server's IP address (A record, and AAAA for IPv6).
3. Open ports 80 and 443 in the server's firewall (80 is used to obtain the certificate).
4. On the server:

   ```sh
   git clone https://github.com/sbksba/kneedown && cd kneedown/deploy/vps
   cp .env.example .env
   $EDITOR .env          # DOMAIN, ACME_EMAIL, optionally IMPORT_TOKEN
   docker compose up -d  # or: podman compose up -d
   ```

5. Open `https://pits.example.org`. Caddy obtains the Let's Encrypt certificate on the first request and renews it alone.

Updating: `docker compose pull && docker compose up -d`. Pin a release with `KNEEDOWN_VERSION=0.5.0`.

Notes:
- The image must be pullable: make the `kneedown` package public in the repository's GitHub packages settings, or `docker login ghcr.io` on the server.
- Rootless Podman cannot bind ports below 1024 by default: run it as root on the server, or set `net.ipv4.ip_unprivileged_port_start=80`.
- Caddy compresses pages but not the live streams, and passes Server-Sent Events through at once.

## Laptop at the track (HTTPS tunnel)

```sh
deploy/trackside.sh                         # Cloudflare quick tunnel
deploy/trackside.sh --tunnel tailscale      # Tailscale Funnel
deploy/trackside.sh --public-url https://pits.example.org   # your own tunnel
```

The script starts the container with Podman (or Docker) on `127.0.0.1` only, starts the tunnel, passes its address as `PUBLIC_URL`, opens the pits' screen and stops everything on Ctrl-C. Data stays in the `kneedown-data` volume. If the published image cannot be pulled (the ghcr package is private, or no release yet), it uses the local build `localhost/motogp-stints:latest` made by `podman compose build`; it also stops early when the port is already taken. Options: `--port`, `--image` (or `KNEEDOWN_IMAGE`, e.g. `localhost/motogp-stints:latest` for a local build); `SEED_DEMO`, `SEED_TRIBUTE` and `LIVE_SOURCE` are passed through.

- **Cloudflare quick tunnel** (default): needs only `cloudflared` (Fedora: `sudo dnf install https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-x86_64.rpm`), no account. The address changes on every start, so riders scan the new QR code each day. Cloudflare presents quick tunnels as a testing tool with no uptime guarantee and a limit of 200 requests in flight, which is ample for a group. They do not pass Server-Sent Events: the pits' screen on the laptop is not affected (it talks to the server directly), and friends following a rider through the tunnel fall back to reading the latest update every 2 seconds.
- **Tailscale Funnel**: a fixed `https://<machine>.<tailnet>.ts.net` address, so printed QR codes keep working. Needs a Tailscale account, `tailscale up` on the laptop and Funnel allowed for it in the tailnet's settings. The script runs `tailscale funnel --bg --https=443 localhost:<port>` and turns it off on exit.
- **Your own tunnel** (a named Cloudflare Tunnel on your domain, a reverse proxy…): point it at `http://127.0.0.1:8000` and give its address with `--public-url`.

The laptop needs internet access for the tunnel (phone hotspot or the circuit's Wi-Fi); the riders' phones use their own mobile data.
