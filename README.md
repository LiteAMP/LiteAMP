<p align="center">
  <img src="public/assets/mark.svg" width="88" height="88" alt="LiteAMP logo">
</p>

<h1 align="center">LiteAMP</h1>

<p align="center">
  <strong>Local PHP development for Windows, macOS and Linux.</strong><br>
  Start Apache and PHP, choose a database, and open your site from one lightweight desktop app.
</p>

<p align="center">
  <a href="https://github.com/LiteAMP/LiteAMP/releases"><img alt="Latest LiteAMP release including betas" src="https://img.shields.io/github/v/release/LiteAMP/LiteAMP?include_prereleases&amp;label=release&amp;color=6749ed"></a>
  <a href="https://github.com/LiteAMP/LiteAMP/actions/workflows/desktop.yml"><img alt="Desktop builds and tests" src="https://github.com/LiteAMP/LiteAMP/actions/workflows/desktop.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/github/license/LiteAMP/LiteAMP?color=6749ed"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/LiteAMP/LiteAMP/releases">Download LiteAMP</a></strong> ·
  <a href="#run-a-site">Quick start</a> ·
  <a href="#gallery">Screenshots</a> ·
  <a href="docs/user-guide.md">User guide</a> ·
  <a href="CONTRIBUTING.md">Contribute</a> ·
  <a href="#support-liteamp">Support LiteAMP</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
  <img src="docs/screenshots/overview.png" alt="LiteAMP running a local WordPress store with Apache, PHP and MySQL. PostgreSQL is stopped and the mail tester has four messages." width="100%">
</picture>

Run a WordPress shop with MySQL and a test inbox, switch to a PostgreSQL-backed API, or open a plain PHP page with no database. LiteAMP runs one project at a time and remembers its services, local address and settings. You can use your own code or start from a PHP, WordPress or Joomla template.

## Download

Open [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases) and expand **Assets** on the version you want. The installer includes the desktop app. Apache, PHP and databases install separately.

| Platform | Choose the file ending in | Runtime setup |
| --- | --- | --- |
| Windows x64 | `windows-x64-setup.exe` | Install Apache and PHP in **Settings → Runtimes**. |
| macOS on Apple silicon | `macos-arm64.dmg` | Install Apache and PHP with Homebrew. |
| Ubuntu 24.04 x64 | `linux-amd64.deb` | Install Apache and PHP with APT. |

> **Beta** · The full stack has been tested on Windows x64. We welcome hands-on testing on macOS and Ubuntu. Installers are unsigned and the macOS app is unnotarized. [Verify the checksum](docs/releases.md#beta-acceptance-checks) and back up existing databases before upgrading.

## Run a site

**Start with the included Welcome project.** All you need for your first page is Apache and PHP.

1. **Set up Apache and PHP.** On Windows, open **Settings → Runtimes**, choose **Check for updates**, then install both. On macOS or Linux, [follow the platform instructions](docs/user-guide.md#install-liteamp) and check **Executable paths**.
2. **Open your first page.** In **Overview**, select **Welcome** and click **Start & open**. The page shows your PHP version and available database drivers.
3. **Bring your own code.** Choose **Add project → Existing folder** and select your site's document root. If your framework has a `public` folder containing `index.php`, select that folder.

Starting from scratch? Choose **PHP starter** to create an editable `index.php`. For **WordPress** or **Joomla**, install MySQL first, then use **Add project** to create the site, database and administrator account. [See the template walkthrough](docs/user-guide.md#create-a-project-from-a-template).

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

See [Contributing](CONTRIBUTING.md) for the code layout and test commands. The [release guide](docs/releases.md) covers the Make shortcuts, local packages and GitHub drafts.

## Get involved

- **Need help?** Try [troubleshooting](docs/user-guide.md#troubleshooting) or [ask a question](https://github.com/LiteAMP/LiteAMP/discussions/categories/q-a).
- **Found a bug or have a feature request?** [Open an issue](https://github.com/LiteAMP/LiteAMP/issues/new/choose). Use sample data and remove credentials and private paths.
- **Found a security problem?** [Report it privately](SECURITY.md).
- **Want to help build LiteAMP?** [Test the beta or send a pull request](CONTRIBUTING.md). Please follow our [code of conduct](CODE_OF_CONDUCT.md).

## Support LiteAMP

Donations and sponsorships are welcome. If you'd like to support LiteAMP, [start a sponsorship conversation in Discussions](https://github.com/LiteAMP/LiteAMP/discussions/new?category=general&title=Supporting%20LiteAMP). Discussions are public, so keep payment and contact details private.

You can also help by sharing your setup, improving the guide or testing a release on your platform.

LiteAMP is open source under the [MIT license](LICENSE).
