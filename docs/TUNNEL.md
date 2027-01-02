# Give Arivu a public address

[Back to the README](../README.md)

Claude on the web and ChatGPT connect from their own companies' computers, so they need an `https` address on the internet. This page adds one to a Cloudflare Tunnel that you already run and manage in the Cloudflare dashboard. Nothing has to be installed or opened in your firewall.

These steps have not been run for Arivu yet. Cloudflare changes its menus now and then.

## What becomes public

With `ARIVU_PUBLIC_URL` set, the public name serves only:

- `/mcp`, which needs a key or a signed-in app,
- `/healthz`, which says that Arivu is running,
- the sign-in pages and addresses for apps (`/oauth/...`, `/.well-known/...`), and the permission page that asks for your password.

The website (your memories, Settings, Connected AIs) is **not** served on the public name. Keep using it at your private address as before.

## Before you start

1. Set a strong website password: `./run.sh password`. Anyone on the internet can try to guess it on the permission page. Arivu slows guessing down, but a long password is what protects you.
2. [Make a backup](BACKUP.md). This version upgrades the memory file, and an older Arivu cannot open it again.
3. Find the address Arivu listens on. It is the value of `ARIVU_BIND`, or `127.0.0.1:9010` if you never set it. It is also in the line Arivu prints when it starts.
4. Choose a name under a domain in your Cloudflare account, such as `memory.example.com`. Use one level only (`memory.example.com`, not `a.memory.example.com`).

## 1. Start Arivu with its public address

Add `ARIVU_PUBLIC_URL` to the settings you already start it with, then stop Arivu and start it again. With the [service](INSTALL.md#keep-it-running), put the line in `~/.config/arivu/arivu.env` and run `systemctl --user restart arivu`. Without the service:

```bash
ARIVU_PUBLIC_URL=https://memory.example.com ./run.sh
```

If you set `ARIVU_BIND`, `ARIVU_STATE` or `ARIVU_HOST` before, keep them. The public address must start with `https://` and have no path.

You do **not** need to add the public name to `ARIVU_HOST`. Arivu already answers to it. Adding it there opens the **whole website** on the internet, protected only by your password, so do that only if you mean to.

Do not set `ARIVU_HTTPS=1` for this. The cookies sent to the public name are marked secure by themselves, and `ARIVU_HTTPS=1` would stop you signing in at a private `http` address.

## 2. Add the route in Cloudflare

1. In the Cloudflare dashboard, go to **Networking**, then **Tunnels**, and select your tunnel. Pick the one whose connector runs on the computer that runs Arivu.
2. On the **Routes** tab, select **Add route**, then **Published application**.
3. Enter the subdomain (`memory`) and choose your domain.
4. In **Service URL**, enter `http://` and the address from step 3 above, such as `http://127.0.0.1:9010`.
5. Select **Add route**.

Leave other settings as they are. In particular, do not set **HTTP Host Header**: Arivu uses that name to tell the internet from your private network, and changing it could open the website to the internet.

`127.0.0.1` works only when `cloudflared` runs directly on the computer. If it runs in a container, `127.0.0.1` means the container itself, and Arivu must listen on an address the container can reach.

Do not put a Cloudflare Access login in front of this name: Claude and ChatGPT cannot pass it. If an app later says it cannot reach the server, check whether a Cloudflare security rule or bot protection is blocking it, as these apps are automated visitors.

Source: <https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/get-started/create-remote-tunnel/>

## 3. Check it

Replace the name with yours:

```bash
curl https://memory.example.com/healthz
curl https://memory.example.com/.well-known/oauth-protected-resource/mcp
curl -i https://memory.example.com/
```

The first answers `{"ok":true,...}`. The second shows `"resource":"https://memory.example.com/mcp"`. The third is `404`: your website is not public.

Then add the app: [Claude on the web](CONNECT.md#claude-on-the-web-or-the-phone) or [ChatGPT](CONNECT.md#chatgpt).

## If the permission page says to wait

Five wrong passwords make everyone on the public name wait, up to a minute at a time. If someone keeps guessing, open the same page through your private address instead: in the browser's address bar, replace `https://memory.example.com` with your private address, such as `http://127.0.0.1:9010`, keep everything after it, and press Enter. Guessing on the public name does not slow that down.

## How to undo

1. In Cloudflare, open the same tunnel, go to **Routes**, and delete the route you added. Then look under **DNS** for a record with the name you chose, and delete it if it is still there.
2. Start Arivu without `ARIVU_PUBLIC_URL`. All signing in stops at once: the sign-in addresses are gone and tokens are refused. Keys keep working.
3. To end every signed-in app at once, set a new password with `./run.sh password`. To end one app for good, turn it off under **Connected AIs**, or run `./run.sh key off NUMBER`. Otherwise it works again if you set the same public address again.
