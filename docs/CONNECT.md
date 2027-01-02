# Connecting AI apps

[Back to the README](../README.md)

Your AI apps talk to Arivu through a standard called MCP. Each app needs two things: Arivu's **address** and its own **key**.

**The address** has this form:

```text
http://SERVER:9010/mcp
```

Put the right name in place of `SERVER`:

| Where the AI app runs | Write in place of `SERVER` |
|---|---|
| On the same computer as Arivu | `127.0.0.1` |
| On another computer | The private address of the Arivu computer. First do [Use it from other computers](INSTALL.md#use-it-from-other-computers) |

Arivu itself uses plain `http`. Never open port 9010 to the internet. Apps on the web reach it through [a tunnel with `https`](TUNNEL.md).

**On this page**

1. [Make a key](#1-make-a-key)
2. Set up your app: [Claude Code](#claude-code), [Claude Desktop](#claude-desktop), [Codex](#codex-cli), [OpenCode](#opencode), [Claude web](#claude-on-the-web-or-the-phone), [ChatGPT](#chatgpt), [Gemini](#gemini-app), [Grok](#grok), [Antigravity](#antigravity-google), [VS Code](#vs-code), [Cursor](#cursor), [another app](#another-app)
3. [Apps that only start local programs](#3-apps-that-only-start-local-programs)
4. [If it does not work](#4-if-it-does-not-work)

---

## 1. Make a key

Run these in the Arivu folder. The server can be running.

Make a key for one AI. Give it a name you will remember:

```
./run.sh key add "My laptop"
```

Make a read-only key. It can search and read memories, but it cannot save or change anything:

```
./run.sh key add "Work laptop" --read-only
```

The key is shown **once**, on the screen. Copy it now. If you lose it, make a new key and turn the old one off.

List all keys. Each line shows a number (ID), the name, whether it is on or off, and when it was last used:

```
./run.sh key list
```

Turn a key off. It stops working on the next request. Use the number from the list:

```
./run.sh key off 2
```

Keep one key for each AI. If one app is lost or stolen, turn only its key off.

### Keep the key where your app can find it

Most apps below read the key from a setting named `ARIVU_KEY`, so that the key is not written in the app's own files. Set it like this:

```bash
export ARIVU_KEY="paste-your-key-here"
```

This lasts until you close the terminal window, and works only for apps you start **from that window**.

To keep it, put the same line at the end of the file `~/.bashrc` (on a Mac: `~/.zshrc`), then open a new window. The key is then in that file as plain text, so do not share the file.

If you use two apps on one computer, give each its own name, such as `ARIVU_KEY_CODEX`, and use that name in the app's settings below.

---

## 2. Set up each app

### Claude Code

Run this once. It adds Arivu for all your projects. The single quotes keep the text `${ARIVU_KEY}` as written, so the real key is not saved in the command history or the config:

```
claude mcp add --transport http --scope user arivu http://SERVER:9010/mcp --header 'Authorization: Bearer ${ARIVU_KEY}'
```

For one project only, put this file at the top of the project as `.mcp.json`:

```json
{
  "mcpServers": {
    "arivu": {
      "type": "http",
      "url": "http://SERVER:9010/mcp",
      "headers": {
        "Authorization": "Bearer ${ARIVU_KEY}"
      }
    }
  }
}
```

Check it works:

```
claude mcp list
```

Then start `claude` and type `/mcp`. Arivu should show a checkmark and its tools.

Checked: https://code.claude.com/docs/en/mcp

### Claude Desktop

Claude Desktop starts a small free helper program, [`mcp-remote`](https://github.com/geelen/mcp-remote), which passes messages to Arivu. This runs on your own computer, so Arivu can stay on your private network.

1. Install [Node.js](https://nodejs.org) 18 or newer.
2. In Claude Desktop, open **Settings**, then **Developer**, then **Edit Config**. This opens the file `claude_desktop_config.json`.
3. Put this in it, with your address and key. If the file already has other servers, add only the `arivu` part:

   ```json
   {
     "mcpServers": {
       "arivu": {
         "command": "npx",
         "args": [
           "-y",
           "mcp-remote@0.21.4",
           "http://SERVER:9010/mcp",
           "--allow-http",
           "--header",
           "Authorization:${AUTH_HEADER}"
         ],
         "env": {
           "AUTH_HEADER": "Bearer YOUR_KEY"
         }
       }
     }
   }
   ```

   Write `Authorization:${AUTH_HEADER}` without a space, as shown.

4. Close Claude Desktop completely and open it again.

The key is in this file as plain text, so do not share the file.

Checked: the helper works with Arivu on Linux. Claude Desktop itself is not tested yet.

### Claude on the web or the phone

Needs a public `https` address: do [TUNNEL.md](TUNNEL.md) first. No key is used. Claude opens a page of Arivu where you type your website password.

1. On claude.ai, open <https://claude.ai/customize/connectors>.
2. Select **Add**, then **Add custom connector**.
3. Enter `https://memory.example.com/mcp` (your own name), then **Continue**.
4. Keep the sign-in choice Claude detects: OAuth, with automatic registration. Select **Add**.
5. Select **Connect**. On Arivu's page, check the app and address, choose what it may do (read only is preselected; pick read and change if it should save), type your password, and select **Allow**.

On Team and Enterprise plans an Owner adds the connector. The Free plan allows one custom connector. A connector added on the web also works in the Claude desktop and phone apps.

Arivu is tested against the documented steps, but **not yet with the real Claude**.

Checked: <https://claude.com/docs/connectors/custom/remote-mcp> and <https://claude.com/docs/connectors/building/authentication>

### ChatGPT

Needs a public `https` address: do [TUNNEL.md](TUNNEL.md) first.

**Check your plan first.** OpenAI's help page says custom MCP servers are for ChatGPT Business and Enterprise or Edu, on the web only, and in Business and Enterprise only admins and owners add them. Plus and Pro are not listed there.

1. Open <https://chatgpt.com/plugins>, select **+**, then **Add custom MCP server**.
2. Give it a name, and under Connection enter `https://memory.example.com/mcp`.
3. Choose OAuth as the authentication, with dynamic client registration if it asks how.
4. Accept the warning and select **Create as a plugin**.
5. Install the plugin. On Arivu's page, choose what it may do and type your password.

For deep research and company knowledge, Arivu gives ChatGPT the two tools it asks for, `search` and `fetch`. The links in their results open only if the public name also serves the website (see [TUNNEL.md](TUNNEL.md)).

**Not yet tried with the real ChatGPT.**

Checked: <https://help.openai.com/en/articles/12584461-developer-mode-and-mcp-apps-in-chatgpt>, <https://developers.openai.com/plugins/deploy/connect-chatgpt> and <https://developers.openai.com/api/docs/mcp>

### Gemini app

Google's help page says custom apps are only for people **18 or over, in the US**, with a personal Google account, History kept on, and the app in English. Outside that, it is **not supported**.

1. On gemini.google.com on a computer, open **Settings**, then **Connected Apps** (under **Personal Intelligence** if you do not see it).
2. Under **Custom apps**, add one with `https://memory.example.com/mcp`.
3. Select **Next** and follow the steps. Arivu supports the automatic registration Google describes.

**Not tried.** Which return address Gemini uses is not documented, so Arivu's permission page will say it does not know the address. Check that you started it yourself.

Checked: <https://support.google.com/gemini/answer/17209137>

### Grok

1. Open <https://grok.com/connectors>, select **New Connector**, then **Custom**.
2. Enter `https://memory.example.com/mcp` and complete the sign-in.

On Grok Business and Enterprise a team admin may have to add the connector first.

**Not confirmed:** Grok's page does not say which kind of sign-in it uses, so it may or may not work with Arivu. **Not tried.**

Checked: <https://docs.grok.com/grok/connectors>

### Other web chatbots

Not checked. An app that follows the MCP sign-in rules, with PKCE and dynamic client registration, should work with the public address. Arivu does not offer Client ID Metadata Documents.

### Codex CLI

Open the file `~/.codex/config.toml` (create it if it is missing). Add:

```toml
[mcp_servers.arivu]
url = "http://SERVER:9010/mcp"
bearer_token_env_var = "ARIVU_KEY"
```

This tells Codex to read the key from the `ARIVU_KEY` variable. Start Codex from a terminal where `ARIVU_KEY` is set.

Check it works:

```
codex mcp list
```

Then start `codex` and type `/mcp`. Arivu should be listed as active.

Checked: https://learn.chatgpt.com/docs/extend/mcp?surface=cli (the page that the OpenAI Codex docs link to)

### OpenCode

Create the file `opencode.jsonc` in your project folder. Add:

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "arivu": {
        "type": "remote",
        "url": "http://SERVER:9010/mcp",
        "oauth": false,
        "headers": {
          "Authorization": "Bearer {env:ARIVU_KEY}"
        }
      }
    }
  }
}
```

`"oauth": false` tells OpenCode that this server uses a key, not a login. `{env:ARIVU_KEY}` reads the key from your environment.

Check it works:

```
opencode mcp list
```

Arivu should show `connected`. If it says `needs authentication`, check that `"oauth": false` is there.

Note: the official page shows the `mcp.servers` layout. Older OpenCode versions may use a different layout. Not confirmed for older versions.

Checked: https://opencode.ai/docs/mcp-servers

### Antigravity (Google)

Open the file `~/.gemini/config/mcp_config.json`. In the app you can click **Copy Config File Path** in the MCP Servers header to find it. Add:

```json
{
  "mcpServers": {
    "arivu": {
      "serverUrl": "http://SERVER:9010/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_KEY"
      }
    }
  }
}
```

Keeping the key out of this file: **Not confirmed.** The official page shows the key as plain text only. Keep this file private.

Check it works: in the app, open **Plugins**, then **Installed**, then **MCP Servers**. A green dot means it is connected. In the terminal you can also run `agy mcp list`.

Checked: https://antigravity.google/docs/mcp

### VS Code

Adding the server through the app menu is confirmed. To do it:

1. Open the Command Palette (`Ctrl+Shift+P` or `Cmd+Shift+P`).
2. Run **MCP: Add Server**.
3. Choose **HTTP**, enter `http://SERVER:9010/mcp`, and give the server the ID `arivu`.

Writing the key into a file, and keeping it in an environment variable or a hidden prompt: **Not confirmed.** The official reference page says the older `.vscode/mcp.json` format is being removed in February 2027. Do not write that file by hand until you check the current format.

Checked: https://code.visualstudio.com/docs/copilot/customization/mcp-servers (the reference page is https://code.visualstudio.com/docs/agents/reference/mcp-configuration)

### Cursor

**Not confirmed.** The official Cursor MCP page could not be read. Its link goes to another site, and I did not use that site. Check Cursor's own MCP page before you set this up.

### Another app

Look in the app's settings for "MCP servers", "connectors" or "tools", and fill in:

| The app asks for | Give it |
|---|---|
| Type or transport | HTTP, also called "Streamable HTTP". Not SSE |
| URL | `http://SERVER:9010/mcp` |
| Header name | `Authorization` |
| Header value | `Bearer YOUR_KEY` |

If it can only start a program, use [the next section](#3-apps-that-only-start-local-programs). If it offers only a login (OAuth), it needs [a public address](TUNNEL.md).

---

## 3. Apps that only start local programs

Some apps cannot connect to a web address. They start a program on your computer and talk to it. For these, use `arivu stdio`. It reads two settings:

- `ARIVU_URL`: `http://SERVER:9010/mcp`
- `ARIVU_KEY`: your key

Try it in a terminal first:

```
export ARIVU_URL="http://SERVER:9010/mcp"
export ARIVU_KEY="paste-your-key-here"
./run.sh stdio
```

Then tell the app to start this program. Use the full path to `run.sh`, and give `stdio` as the only argument. Example in the usual JSON shape:

```json
{
  "mcpServers": {
    "arivu": {
      "command": "/PATH/TO/arivu/run.sh",
      "args": ["stdio"],
      "env": {
        "ARIVU_URL": "http://SERVER:9010/mcp",
        "ARIVU_KEY": "${ARIVU_KEY}"
      }
    }
  }
}
```

If the app does not read `${ARIVU_KEY}`, put the real key in the file. Then make sure only you can read that file.

`stdio` takes no other arguments. Put the key in `ARIVU_KEY`, not on the command line.

---

## 4. If it does not work

See [Connecting an AI app](TROUBLESHOOTING.md#connecting-an-ai-app) in the troubleshooting page. The most common causes:

- Arivu is not running. Check with `curl http://127.0.0.1:9010/healthz`.
- `ARIVU_KEY` is not set in the window where you started the app.
- The address has `https` instead of `http`, or `/mcp` is missing at the end.

## Next

[Learn what to say to your AI](USING.md), and [make it use Arivu without being asked](USING.md#make-your-ai-use-it-without-being-asked).
