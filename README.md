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

**Beta 2 preview** · The screenshots show the current development build. [Beta 1](https://github.com/LiteAMP/LiteAMP/releases/tag/v1.0.0-beta.1) is the latest published release and runs one site at a time.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
  <img src="docs/screenshots/overview.png" alt="Two sites running in LiteAMP. Harbor Goods uses Apache, PHP 8.6 and MySQL, with four messages in its test inbox." width="100%">
</picture>

Run a WordPress shop and a Joomla site [side by side](docs/user-guide.md#run-sites-side-by-side). Give each site its own PHP version, database and test inbox. Start from an existing folder or a PHP, WordPress or Joomla template.

Working on an older extension? [Test Joomla 3 with PHP 7.4](docs/user-guide.md#legacy-php-for-joomla-3) while the rest of your projects stay on PHP 8. [Composer](docs/user-guide.md#use-composer) uses the PHP build you choose for each site. You can [manage extensions](docs/user-guide.md#manage-php-extensions) and [configure Xdebug](docs/user-guide.md#debug-with-xdebug) separately for each build.

## Download

Open [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases) and expand **Assets** on the version you want. The installer includes the desktop app. Apache, PHP and databases install separately.

| Platform | Choose the file ending in | Runtime setup |
| --- | --- | --- |
| Windows x64 | `windows-x64-setup.exe` | Install Apache and PHP in **Settings → Runtimes**. |
| macOS on Apple silicon | `macos-arm64.dmg` | Install Apache and PHP with Homebrew. |
| Ubuntu 24.04 x64 | `linux-amd64.deb` | Install Apache and PHP with APT. |

**Already on Beta 1?** Install Beta 2 manually once it is published. After that, you can [update inside LiteAMP](docs/user-guide.md#update-liteamp) from **About LiteAMP**.

> **Beta** · The full stack has been tested on Windows x64. We welcome hands-on testing on macOS and Ubuntu. Installers lack OS publisher signatures and the macOS app is unnotarized. [Verify the checksum](docs/releases.md#beta-acceptance-checks) and back up existing databases before upgrading.

## Run a site

**Start with the included Welcome project.** All you need for your first page is Apache and PHP.

1. **Set up Apache and PHP.** On Windows, open **Settings → Runtimes**, choose **Check for updates**, then install both. On macOS or Linux, [follow the platform instructions](docs/user-guide.md#install-liteamp) and check **Executable paths**.
2. **Open your first page.** In **Overview**, select **Welcome** and click **Start & open**. The page shows your PHP version and available database drivers.
3. **Bring your own code.** Choose **Add project → Existing folder** and select your site's document root. If your framework has a `public` folder containing `index.php`, select that folder.

Starting from scratch? Choose **PHP starter** to create an editable `index.php`. For **WordPress** or **Joomla**, install MySQL first, then use **Add project** to create the site, database and administrator account. [See the template walkthrough](docs/user-guide.md#create-a-project-from-a-template).

## Gallery

Select a screenshot to open it at full size. These Beta 2 previews use sample projects, test email and simulated update information.

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/templates.png"><img src="docs/screenshots/templates.png" alt="Add project dialog with WordPress selected and a local address generated for Juniper Journal"></a>
      <br><strong>Start from a template</strong><br>
      Pick a project name and let LiteAMP suggest a folder and local URL.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/projects.png"><img src="docs/screenshots/projects.png" alt="Two sites running on PHP 8.6 and 8.5, with individual controls and a filter for running projects"></a>
      <br><strong>Run sites side by side</strong><br>
      Start individual sites, filter running projects and choose PHP versions.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/composer.png"><img src="docs/screenshots/composer.png" alt="Composer completing an install from the Harbor Goods lock file using PHP 8.6"></a>
      <br><strong>Run Composer for a project</strong><br>
      Install dependencies and read the command output in LiteAMP.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/mail.png"><img src="docs/screenshots/mail.png" alt="A sample order confirmation in LiteAMP's local SMTP inbox"></a>
      <br><strong>Test email locally</strong><br>
      Inspect a password reset or an order confirmation in the test inbox.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/legacy-php.png"><img src="docs/screenshots/legacy-php.png" alt="The Windows runtime catalog with PHP 7.4 through 7.0 and PHP 5.6 available alongside PHP 8"></a>
      <br><strong>Test an older site</strong><br>
      Install legacy PHP on Windows for a trusted local project and keep your workspace default.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/php.png"><img src="docs/screenshots/php.png" alt="PHP settings for debug mode, OPcache, memory and file uploads in dark mode"></a>
      <br><strong>Adjust PHP settings</strong><br>
      Turn on debugging or raise the upload limit for a large import.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/extensions.png"><img src="docs/screenshots/extensions.png" alt="PHP 8.6 extension switches and a notice that applying changes will restart Harbor Goods"></a>
      <br><strong>Choose extensions by PHP version</strong><br>
      Search installed modules and see which sites a change affects.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/xdebug.png"><img src="docs/screenshots/xdebug.png" alt="Trigger-based debugging on PHP 8.5 with a listener detected on port 9003"></a>
      <br><strong>Debug a request</strong><br>
      Check the local IDE connection before trying a breakpoint.
    </td>
  </tr>
</table>

[Light dashboard](docs/screenshots/overview.png) · [Dark dashboard](docs/screenshots/overview-dark.png) · [In-app update check](docs/screenshots/app-updates.png)

## Everyday tasks

| I want to… | Where to go |
| --- | --- |
| Test two sites on different PHP versions | On Windows, add builds in **Settings → Runtimes → PHP versions**. In **Projects**, click the PHP label for each site and choose a version. [How to run several sites](docs/user-guide.md#run-sites-side-by-side) |
| Run an existing Joomla 3.10 site | Choose **Add project → Existing folder**. On Windows, try PHP 7.4.33 under **Legacy PHP**. [Legacy PHP setup and limitations](docs/user-guide.md#legacy-php-for-joomla-3) |
| Run Composer with the project's PHP | Open **Composer**, install it once, choose the project and run `install` or a custom command. Apache can stay stopped. [Composer setup and updates](docs/user-guide.md#use-composer) |
| Enable a PHP extension | Open **Settings → PHP → Extensions**, choose a build and search for the module. LiteAMP shows which sites will restart before you apply. [Manage extensions](docs/user-guide.md#manage-php-extensions) |
| Pause at a breakpoint | Open **Settings → PHP → Xdebug**, start listening in your IDE and add `?XDEBUG_TRIGGER=1` to your local URL. [Set up step debugging](docs/user-guide.md#debug-with-xdebug) |
| Open `https://shop.localhost` | In **Project settings**, set the domain, enable HTTPS and choose **Use 80 / 443**. Follow [local certificate setup](docs/user-guide.md#one-time-https-trust). |
| Connect a database | Enable MySQL or PostgreSQL, start the project and choose **Databases → Connection**. [Copy the connection details](docs/user-guide.md#connect-a-database) into your local configuration. |
| Catch outgoing mail | Enable **Mail tester** and use **Mail → Copy .env**. The default SMTP address is `127.0.0.1:1025`. [Only mail routed to the tester is captured](docs/user-guide.md#mail-tester). |
| Keep a site running after closing the window | Enable **Settings → General → Window behavior → Close to the system tray**. Use **Stop & Quit** from the tray menu when you're done. [Startup and tray options](docs/user-guide.md#startup-and-window-behavior) |
| Check for a new LiteAMP version | From Beta 2 onward, choose **About LiteAMP → Check for updates**. You can also turn off daily checks there. [How app updates work](docs/user-guide.md#update-liteamp) |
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
