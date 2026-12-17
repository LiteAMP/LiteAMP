<p align="center">
  <img src="public/assets/mark.svg" width="72" height="72" alt="">
</p>

<h1 align="center">LiteAMP</h1>

<p align="center">
  <strong>A lightweight desktop app for local PHP development.</strong><br>
  Start Apache and PHP, add the databases you need, and open your site in a browser.
</p>

<p align="center">
  <a href="#run-a-site">Get started</a> ·
  <a href="#gallery">Screenshots</a> ·
  <a href="docs/user-guide.md">User guide</a> ·
  <a href="https://github.com/LiteAMP/LiteAMP/releases">Releases</a> ·
  <a href="docs/releases.md">Build a release</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
  <img src="docs/screenshots/overview.png" alt="LiteAMP running a local WordPress store with Apache, PHP and MySQL. PostgreSQL is stopped and the mail tester has four messages." width="100%">
</picture>

LiteAMP runs one project at a time. Your WordPress store can start MySQL and a test inbox, your API can use PostgreSQL, and a plain PHP page can run without either database. Each project remembers its local address, services and database credentials.

## Run a site

**Start with the included Welcome project.** All you need for your first page is Apache and PHP.

1. **Get LiteAMP.** Look for a beta installer on [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases). If a package isn't available yet, [run from source](#run-from-source).
2. **Set up Apache and PHP.** On Windows x64, open **Settings → Runtimes**, choose **Check for updates**, then install both. On macOS or Linux, [install the runtimes with your package manager](docs/user-guide.md#install-liteamp) and check **Executable paths**.
3. **Open your first page.** In **Overview**, select **Welcome** and click **Start & open**. The page shows your PHP version and available database drivers.
4. **Bring your own code.** Choose **Add project → Existing folder** and select your site's document root. If your framework has a `public` folder containing `index.php`, select that folder.

Starting from scratch? Choose **PHP starter** to create an editable `index.php`. For **WordPress** or **Joomla**, install MySQL first, then use **Add project** to create the site, database and administrator account. [See the template walkthrough](docs/user-guide.md#create-a-project-from-a-template).

> **Beta status** — The full stack has been tested on Windows x64. macOS on Apple silicon and Ubuntu x64 still need native desktop testing. The beta packages are unsigned. Use trusted projects and back up your databases before upgrading.

## Gallery

Select a screenshot to see it at full size. These examples use fictional projects and test email.

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/templates.png"><img src="docs/screenshots/templates.png" alt="Add project dialog with WordPress selected and a local address generated for Juniper Journal"></a>
      <br><strong>Start from a template</strong><br>
      Pick a project name and let LiteAMP suggest a folder and local URL.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/projects.png"><img src="docs/screenshots/projects.png" alt="Projects in dark mode, showing folders, local URLs and the services each project uses"></a>
      <br><strong>Switch projects</strong><br>
      Pin favorite sites and see which services each one starts.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/mail.png"><img src="docs/screenshots/mail.png" alt="A sample order confirmation in LiteAMP's local SMTP inbox"></a>
      <br><strong>Test email locally</strong><br>
      Inspect a password reset or an order confirmation in the test inbox.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/php.png"><img src="docs/screenshots/php.png" alt="PHP settings for debug mode, OPcache, memory and file uploads in dark mode"></a>
      <br><strong>Adjust PHP settings</strong><br>
      Turn on debugging or raise the upload limit for a large import.
    </td>
  </tr>
</table>

[Light dashboard](docs/screenshots/overview.png) · [Dark dashboard](docs/screenshots/overview-dark.png)

## Everyday tasks

| I want to… | Where to go |
| --- | --- |
| Open `https://shop.localhost` | In **Project settings**, set the domain, enable HTTPS and choose **Use 80 / 443**. Follow [local certificate setup](docs/user-guide.md#one-time-https-trust). |
| Connect a database | Enable MySQL or PostgreSQL, start the project and choose **Databases → Connection**. [Copy the connection details](docs/user-guide.md#connect-a-database) into your local configuration. |
| Catch outgoing mail | Enable **Mail tester** and use **Mail → Copy .env**. The default SMTP address is `127.0.0.1:1025`. [Only mail routed to the tester is captured](docs/user-guide.md#mail-tester). |
| Keep a site running after closing the window | Enable **Settings → General → Window behavior → Close to the system tray**. Use **Stop & Quit** from the tray menu when you're done. [Startup and tray options](docs/user-guide.md#startup-and-window-behavior) |
| Find a setting or fix a busy port | Press **Ctrl+K** or **⌘K** to search. Check **Logs** or the [troubleshooting guide](docs/user-guide.md#troubleshooting) if a service won't start. |

## Run from source

LiteAMP uses Rust, Tauri 2, Svelte 5 and TypeScript. Install Node.js 24, stable Rust and the [platform build prerequisites](docs/user-guide.md#build-and-test). From the repository root, run the following commands.

```sh
npm ci
npm run desktop
```

With GNU Make installed, `make dev` also starts the app. Use `make build` to package the current version without changing it.

## Release shortcuts

Run `make help` to see the commands. Each release shortcut updates the version and builds an installer **locally**. Add `DRY_RUN=1` to preview changes.

| Command | From `1.0.0-beta.1` | From `1.2.3` |
| --- | --- | --- |
| `make release` | `1.0.0-beta.2` | `1.2.4` |
| `make release:minor` | `1.1.0-beta.1` | `1.3.0` |
| `make release:major` | `2.0.0-beta.1` | `2.0.0` |
| `make release 1.0.0-beta.1` | Rebuild that exact version | Rejected as a downgrade |

The installer and SHA-256 checksum go into `release-output/`. Only add `PUSH=1` when you're ready to push code and a tag to GitHub for a draft release. The first stable version, `1.0.0`, is reserved for after beta testing. See the [release guide](docs/releases.md) for the full workflow.

## Feedback and license

Found a bug? [Open an issue](https://github.com/LiteAMP/LiteAMP/issues) with your OS, LiteAMP version and steps to reproduce it. Remove credentials and private paths from logs before sharing.

[MIT license](LICENSE)
