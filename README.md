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
  <img src="docs/screenshots/overview.png" alt="Two sites running in LiteAMP. Harbor Goods uses Apache, PHP 8.6 and MariaDB, with four messages in its test inbox." width="100%">
</picture>

Run a WordPress shop and a Joomla site [side by side](docs/user-guide.md#run-sites-side-by-side). Give each site its own PHP version, database and test inbox. [Discover existing sites](docs/user-guide.md#discover-existing-sites) in one folder or start from a PHP, WordPress or Joomla template.

Working on an older extension? [Test Joomla 3 with PHP 7.4](docs/user-guide.md#legacy-php-for-joomla-3) while the rest of your projects stay on PHP 8. [Composer](docs/user-guide.md#use-composer) uses the PHP build you choose for each site. You can [manage extensions](docs/user-guide.md#manage-php-extensions) and [configure Xdebug](docs/user-guide.md#debug-with-xdebug) separately for each build.

Before an upgrade, [clone your site](docs/user-guide.md#clone-a-site) to try it on a copy or [save a snapshot](docs/user-guide.md#save-and-restore-a-site) to restore files and data together. You can [browse tables and run SQL](docs/user-guide.md#work-with-data) in MySQL, MariaDB or PostgreSQL without leaving LiteAMP.

## Download

Open [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases) and expand **Assets** on the version you want. The installer includes the desktop app. Apache, PHP and databases install separately. The screenshots below show the [current source build](#run-from-source). Check the release notes to see which features your installer includes.

| Platform | Choose the file ending in | Runtime setup |
| --- | --- | --- |
| Windows x64 | `windows-x64-setup.exe` | Install Apache and PHP in **Settings → Runtimes**. |
| macOS on Apple silicon | `macos-arm64.dmg` | Install Apache and PHP with Homebrew. |
| Ubuntu 24.04 x64 | `linux-amd64.deb` | Install Apache and PHP with APT. |

We've tested the full stack on Windows x64 and welcome hands-on testing on macOS and Ubuntu. The installers lack OS publisher signatures and the macOS app is unnotarized. [Verify the checksum](docs/releases.md#beta-acceptance-checks) and back up existing databases before upgrading.

## Run a site

**Start with the included Welcome project.** All you need for your first page is Apache and PHP.

1. **Set up Apache and PHP.** On Windows, open **Settings → Runtimes**, choose **Check for updates**, then install both. On macOS or Linux, [follow the platform instructions](docs/user-guide.md#install-liteamp) and check **Executable paths**.
2. **Open your first page.** In **Overview**, select **Welcome** and click **Start & open**. The page shows your PHP version and available database drivers.
3. **Bring your own code.** Choose **Add project → Existing folder** and select your site's document root. If your framework has a `public` folder containing `index.php`, select that folder.

**Starting from scratch?** Choose **PHP starter** to create an editable `index.php`. For WordPress or Joomla, install MySQL or MariaDB first. Open **Add project**, pick the CMS, PHP version and database engine, and enter your administrator details. LiteAMP creates the site and database for you.

The wizard [checks for stable releases](docs/user-guide.md#create-a-project-from-a-template) when you open a CMS tab, once a day per CMS. Choose **Refresh** to check sooner. You can reuse a downloaded version offline.

## Gallery

Select any screenshot to open it at full size. The examples use sample projects, test email and simulated update checks.

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/templates.png"><img src="docs/screenshots/templates.png" alt="Add project wizard with WordPress 7.2, PHP 8.6 and MariaDB selected for Juniper Journal"></a>
      <br><strong>Start a WordPress site</strong><br>
      Choose a release, PHP version and database, then review the local address.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/joomla.png"><img src="docs/screenshots/joomla.png" alt="Joomla 3.10.12 and PHP 7.4.33 selected for a local test site, with a legacy support warning"></a>
      <br><strong>Test a Joomla extension</strong><br>
      Pick Joomla 6, 5 or 3. Use legacy PHP only for trusted local tests.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/discovery.png"><img src="docs/screenshots/discovery.png" alt="LiteAMP found four sites in a folder, with Museum and Orchard selected for import"></a>
      <br><strong>Discover existing projects</strong><br>
      Review suggested document roots and URLs, then add several sites in place.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/projects.png"><img src="docs/screenshots/projects.png" alt="Two sites running on PHP 8.6 and 8.5, with individual controls and a filter for running projects"></a>
      <br><strong>Run sites side by side</strong><br>
      Start individual sites, filter running projects and choose PHP versions.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/database.png"><img src="docs/screenshots/database.png" alt="MariaDB table browser showing ten rows from the WordPress wp_terms table"></a>
      <br><strong>Explore a database</strong><br>
      Filter tables by name and preview the rows in your project’s database.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/sql-editor.png"><img src="docs/screenshots/sql-editor.png" alt="SQL editor in dark mode showing the five most recently edited products and their publication status"></a>
      <br><strong>Run SQL</strong><br>
      Save a <a href="docs/screenshots/database-snapshots.png">database snapshot</a> before a migration, then check the results with a query.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/site-snapshots.png"><img src="docs/screenshots/site-snapshots.png" alt="Three full-site snapshots for Harbor Goods with file counts, sizes and restore controls"></a>
      <br><strong>Restore a site</strong><br>
      Save the document root and local databases together before updating a plugin.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/clone-progress.png"><img src="docs/screenshots/clone-progress.png" alt="Harbor Sandbox clone with 10,400 of 16,000 files copied and the current folder visible"></a>
      <br><strong>Clone a site</strong><br>
      <a href="docs/screenshots/clone.png">Choose a new domain and folder</a>, then watch the file count and bytes copied as the clone progresses.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/aliases.png"><img src="docs/screenshots/aliases.png" alt="Harbor Goods with two local domain aliases and wildcard subdomains enabled"></a>
      <br><strong>Try multiple domains</strong><br>
      Give one site extra addresses or test a tenant at <code>store.harbor.localhost</code>.
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/rewrites.png"><img src="docs/screenshots/rewrites.png" alt="URL rewrites in project settings with Use .htaccess selected"></a>
      <br><strong>Test clean URLs</strong><br>
      Route requests to <code>index.php</code> or use a trusted site's Apache rewrite rules.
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
</table>

<details>
<summary><strong>More screenshots of PHP versions, settings, extensions and Xdebug</strong></summary>

<table>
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

</details>

[Light dashboard](docs/screenshots/overview.png) · [Dark dashboard](docs/screenshots/overview-dark.png) · [Open a subdomain](docs/screenshots/subdomains.png) · [In-app update check](docs/screenshots/app-updates.png)

## Everyday tasks

| I want to… | Where to go |
| --- | --- |
| Add several existing sites | In **Projects → Discover projects**, choose their parent folder and review the suggested document roots and URLs. [How discovery works](docs/user-guide.md#discover-existing-sites) |
| Try different domains for one site | Under **Project settings → Domain, ports & HTTPS**, open **Aliases & wildcard**. Try a name such as `store.harbor.localhost`. [Virtual hosts and wildcard HTTPS](docs/user-guide.md#virtual-hosts-and-wildcard-subdomains) |
| Test clean URLs and permalink rules | Choose **URL rewrites** in the same panel. Keep the workspace default, route to `index.php`, serve files directly or enable a trusted `.htaccess`. [Rewrite options](docs/user-guide.md#url-rewrites) |
| Test two sites on different PHP versions | On Windows, add builds in **Settings → Runtimes → PHP versions**. In **Projects**, click the PHP label for each site and choose a version. [How to run several sites](docs/user-guide.md#run-sites-side-by-side) |
| Test an extension on Joomla 3 | Choose **Add project → Joomla → 3.10.12** for a new site or **Existing folder** for a local copy. [Set up PHP 7.4.33](docs/user-guide.md#legacy-php-for-joomla-3) for this project. |
| Run Composer with the project's PHP | Open **Composer**, install it once, choose the project and run `install` or a custom command. Apache can stay stopped. [Composer setup and updates](docs/user-guide.md#use-composer) |
| Enable a PHP extension | Open **Settings → PHP → Extensions**, choose a build and search for the module. LiteAMP shows which sites will restart before you apply. [Manage extensions](docs/user-guide.md#manage-php-extensions) |
| Pause at a breakpoint | Open **Settings → PHP → Xdebug**, start listening in your IDE and add `?XDEBUG_TRIGGER=1` to your local URL. [Set up step debugging](docs/user-guide.md#debug-with-xdebug) |
| Open `https://shop.localhost` | In **Project settings**, set the domain, enable HTTPS and choose **Use 80 / 443**. Follow [local certificate setup](docs/user-guide.md#one-time-https-trust). |
| Connect a database | Choose MySQL or MariaDB, PostgreSQL, or both services. Start the project, open **Databases → Connection** and [copy the details](docs/user-guide.md#connect-a-database) into your local configuration. |
| Inspect or move data | In **Databases**, [browse tables, run SQL or import and export a dump](docs/user-guide.md#work-with-data). Take a database snapshot before trying a migration. |
| Try an upgrade on a copy | In **Projects**, click the history icon and choose [Clone site](docs/user-guide.md#clone-a-site). Each copy gets its own database credentials and ports. |
| Undo changes to files and data | Open **Snapshots and cloning → Snapshots** to [save or restore the whole site](docs/user-guide.md#save-and-restore-a-site). |
| Catch outgoing mail | Enable **Mail tester** and use **Mail → Copy .env**. The default SMTP address is `127.0.0.1:1025`. [Only mail routed to the tester is captured](docs/user-guide.md#mail-tester). |
| Keep a site running after closing the window | Enable **Settings → General → Window behavior → Close to the system tray**. Use **Stop & Quit** from the tray menu when you're done. [Startup and tray options](docs/user-guide.md#startup-and-window-behavior) |
| Check for a new LiteAMP version | Choose **About LiteAMP → Check for updates**. If the button is missing, use [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases). [How app updates work](docs/user-guide.md#update-liteamp) |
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
