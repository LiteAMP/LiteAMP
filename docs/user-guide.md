# LiteAMP user guide

[Overview](../README.md) · [Downloads](https://github.com/LiteAMP/LiteAMP/releases) · [Release guide](releases.md)

LiteAMP can run several local PHP projects at once. Each site can have its own PHP build, MySQL, MariaDB or PostgreSQL database, HTTPS address and test inbox. This guide describes the current source checkout. The 1.0.0-beta.1 installer supports one running project and a shared PHP version.

[Install](#install-liteamp) · [First site](#run-your-first-site) · [Legacy PHP](#legacy-php-for-joomla-3) · [Templates](#create-a-project-from-a-template) · [Composer](#use-composer) · [Databases](#connect-a-database) · [Local URLs](#local-domains-ports-and-https) · [Mail](#mail-tester) · [Tray](#startup-and-window-behavior) · [Settings](#runtime-settings) · [Extensions](#manage-php-extensions) · [Xdebug](#debug-with-xdebug) · [App updates](#update-liteamp) · [Runtime updates](#update-the-runtimes) · [Troubleshooting](#troubleshooting) · [Build](#build-and-test)

## Install LiteAMP

Choose the installer for your computer under **Assets** on [GitHub Releases](https://github.com/LiteAMP/LiteAMP/releases). To build your own copy, see [Build and test](#build-and-test).

The beta packages lack publisher signatures and macOS notarization. [Verify your download](releases.md#beta-acceptance-checks) against the matching SHA-256 in the release's `SHA256SUMS` before installing. Keep your operating system's security checks enabled.

| Platform | Install the app | Prepare Apache and PHP |
| --- | --- | --- |
| Windows x64 | Run the `windows-x64-setup.exe` installer. Check that [WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/), Windows curl and the [x64 Visual C++ runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) are installed. | Use **Settings → Runtimes** to install both. For custom builds, use thread-safe x64 PHP with the matching Apache 2.4 module beside `php.exe`, such as `php8apache2_4.dll` for PHP 8. |
| macOS on Apple silicon | Open the `macos-arm64.dmg` disk image and drag LiteAMP to Applications. | Install Apache and PHP with `brew install httpd php`. Select `httpd`, `php` and the matching `php-fpm` executable. |
| Ubuntu 24.04 x64 | In the download folder, use the actual filename, for example `sudo apt install ./LiteAMP-1.0.0-beta.1-linux-amd64.deb`. | Refresh APT with `sudo apt update`. Typical packages are `apache2`, `php-cli`, `php-fpm`, `php-mysql` and `php-pgsql`. Other Linux distributions use their own package manager. |

Windows x64 has been tested with the full stack. Ubuntu checks under WSL covered the web server and package detection. Native macOS and Linux desktop testing is still pending.

On macOS and Linux, use Apache 2.4, a matching PHP CLI and PHP-FPM, and the PDO drivers your project needs. A package manager may start a separate system service. LiteAMP manages only its own processes. If another server already uses a port, choose another [local URL](#local-domains-ports-and-https).

## Run your first site

1. Launch LiteAMP. A new workspace opens on **Welcome** with all services stopped. Runtime update checks are manual.
2. Open **Settings → Runtimes**. Select **Check for updates** to refresh the list. On Windows x64, choose **Install** for Apache and PHP. If you installed them separately, check **Executable paths** and **Save all**.
3. In **Overview**, choose **Start & open**. The Welcome page reports the PHP version and available database drivers. Use **Start project** when you want to leave your browser closed.
4. To work on existing code, choose **Add project → Existing folder**. Select the directory the browser should see. LiteAMP suggests `public` when it contains `index.php`. Review the address and optional services, then save.
5. Use **Project settings** to change the current project's address or services. Select another project to view its dashboard without stopping the first site.

**Run only trusted projects.** PHP runs with your account's privileges. LiteAMP listens on `127.0.0.1`, ignores `.htaccess` and routes unmatched requests to `index.php` by default. Point the document root at the public part of a framework project to keep private files outside it.

Use **About LiteAMP** to check the installed version, platform and architecture. Press **?** for keyboard shortcuts or **Ctrl+K** (**⌘K** on macOS) to search the workspace. **Alt+T** opens a terminal and **Alt+L** opens logs.

## Discover existing sites

If you keep several sites in one folder, add them together from **Projects → Discover projects**. For a single site, **Add project → Existing folder** still works.

1. Select **Choose folder** and pick the parent of your sites, such as `D:\Sites`. LiteAMP remembers this folder. It checks for new sites when you open Projects or bring that page back into focus. Use **Scan again** to refresh the list manually.
2. Review each suggested document root and local URL. LiteAMP looks for `index.php` or `index.html` in `public`, `web`, `htdocs`, `public_html` and finally the project folder. For example, `Sites/Orchard/public/index.php` becomes a site rooted at `Sites/Orchard/public`.
3. Select the sites you trust and choose **Add projects**. LiteAMP registers the folders in place. It leaves your source files, current selection and running services alone. New projects start stopped, using the workspace PHP version and separate high HTTP ports. For an existing CMS, configure the database, mail and local URLs before starting it.

Discovery checks up to 512 entries at the top level and offers up to 64 sites at once. It skips hidden names beginning with a dot, dependency folders, links, junctions, previously added sites and projects you removed. To restore a removed site, add the folder manually. **Turn off discovery** forgets the parent folder and keeps your projects.

[Preview the discovery list](screenshots/discovery.png)

## Run sites side by side

For example, you can compare a Joomla extension on two local installs using different PHP builds.

1. **Add PHP builds.** On Windows x64, open **Settings → Runtimes → PHP versions**. Install another build alongside the default. This leaves running sites and the default version unchanged. On macOS and Linux, install matching PHP CLI and PHP-FPM versions with your package manager. You can also select their paths in the project editor.
2. **Choose PHP for each site.** In **Projects**, click the PHP label, select an installed version and save. For a custom build, choose its executable and, on Unix, its matching PHP-FPM. The same picker is available when adding a project. **Workspace default** follows runtime updates. An explicit choice keeps that path until you change it.
3. **Pick separate addresses.** For example, use `joomla-a.localhost` and `joomla-b.localhost`. Named sites can both use **80 / 443**. Otherwise choose distinct ports. New projects suggest separate web, database and mail ports.
4. **Start each site** in **Projects**. Click a running site's address to open it. The **Running** filter includes projects running just a database. Click a project name to see its own services, inbox and logs.
5. **Change PHP while testing.** If you change only the PHP version on a running site, **Switch PHP** restarts that site's web server and mail capture. Its databases and the other sites stay up. LiteAMP checks that PHP responds before saving the choice and tries to restore the previous build on failure. Open a new terminal after switching.

**Stop** affects one project. **Stop all** and **Stop & Quit** stop every project. Launch at sign-in starts services only for the last selected project if automatic startup is enabled. Selecting a project never starts it.

If two sites need the same database or SMTP port, use **Edit ports** in Projects and review the suggested ports. See [Change a database port](#change-a-database-port) for project overrides and CMS connections. Update your application's SMTP settings separately.

### Legacy PHP for Joomla 3

For Joomla 3.10, choose **PHP 7.4.33**. We tested Joomla 3.10.12 with that build, Apache and MySQL on Windows. [Joomla 3](https://downloads.joomla.org/cms/joomla3) and [PHP 5 and 7](https://www.php.net/eol.php) are out of support. Use them only with trusted local projects and keep them off public networks.

1. On Windows x64, open **Settings → Runtimes → PHP versions → Legacy PHP**. Choose **Install** beside 7.4.33, 7.3.33, 7.2.34, 7.1.33, 7.0.33 or 5.6.40. PHP 5.6 requires the [Visual C++ 2012 Update 4 Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) for x64. On macOS or Linux, supply matching PHP CLI and PHP-FPM executables yourself.
2. For a fresh installation, choose **Add project → Joomla → 3.10.12 · Legacy**. If your default PHP is too new, choose **Use PHP 7.4.33** to switch just this project. Continue to set up the Super User.
3. For a local copy, choose **Add project → Existing folder**, select the site's root and pick PHP 7.4.33. Check the database settings in `configuration.php` before starting the site.

[![LiteAMP offers to switch this Joomla 3 site from PHP 8.4 to PHP 7.4.33](screenshots/joomla-php.png)](screenshots/joomla-php.png)

Some older builds have limits. PHP before 7.4.4 may fail to connect to MySQL accounts using [modern password authentication](https://www.php.net/manual/en/mysqli.requirements.php). LiteAMP's managed [Composer](https://getcomposer.org/download/) needs PHP 7.2.5 or later. For [Xdebug 3](https://xdebug.org/docs/compat), use a compatible module with PHP 7.2 or later.

## Create a project from a template

Open **Add project → WordPress** or **Add project → Joomla**. The wizard shows a local list immediately. If the last successful check for that CMS was at least 24 hours ago, or this is your first visit, LiteAMP checks the publisher in the background. Choose **Refresh** to check sooner. This happens only in the wizard, so it adds no network requests at startup.

LiteAMP selects the newest listed version by default. Once you start editing, a background check keeps your selection in place. Pick a compatible **PHP version** for the project. LiteAMP suggests an installed build when it finds a mismatch and checks custom PHP paths before downloading the site.

| Template | Stable releases shown | PHP for the LiteAMP installer |
| --- | --- | --- |
| [WordPress](https://wordpress.org/download/releases/) | Newest patch in each minor series of the current major, plus the newest release of the previous major | 7.4.4 or the release's minimum, whichever is higher |
| [Joomla 6](https://downloads.joomla.org/cms/joomla6) | Newest patch in each 6.x minor series | 8.3 or later |
| [Joomla 5](https://downloads.joomla.org/cms/joomla5) | Newest 5.x release | 8.1 or later |
| [Joomla 3](https://downloads.joomla.org/cms/joomla3/3-10-12) | 3.10.12 · Legacy | [7.4.4 through 7.4.x](#legacy-php-for-joomla-3) |

All sites need Apache and PHP. For a CMS, install MySQL or MariaDB and enable MySQLi and JSON. Joomla also needs XML, SimpleXML, mbstring and zlib. **PHP starter** creates an editable `index.php` without a database or download.

1. Choose **Add project**, a template and your versions. Enter a name and select an existing parent folder. LiteAMP creates a new folder and refuses to overwrite an existing one.
2. Review **Domain, ports & HTTPS**. Mail capture is enabled by default for new templates.
3. For WordPress or Joomla, choose **Continue** and enter an administrator username, email and unique password. Save the password before continuing. LiteAMP remembers the username and cannot recover the password.
4. Choose **Create site** or **Create project**. Other sites stay online during installation.
5. Choose **Finish setup** if prompted for domain mapping or HTTPS trust. **Open admin** takes you to `/wp-admin/` for WordPress or `/administrator/` for Joomla.

**If a check fails**, the wizard keeps the last successful list or uses the built-in versions. Choose **Retry** when you're back online. LiteAMP downloads only the version you install. A previously verified archive in `cache/templates` can be reused offline. The first install of a version requires internet access and the system curl executable.

LiteAMP reads the [WordPress update API](https://api.wordpress.org/core/version-check/1.7/) and [Joomla's GitHub releases](https://github.com/joomla/joomla-cms/releases). It checks archive sizes and SHA-256 checksums for Joomla and built-in templates. For newly listed WordPress ZIPs it checks the [publisher's SHA-1 checksum](https://wordpress.org/download/releases/) over HTTPS and records a SHA-256 checksum for future cache checks.

Refreshing the list leaves existing sites unchanged. To update an existing site, back it up and use its CMS dashboard.

Keep `wp-config.php` and `configuration.php` private. They contain the local database password. LiteAMP adds the relevant file to the project's `.gitignore` and can [update the database port](#change-a-database-port) in a standard template installation.

## Use Composer

1. Open **Composer** in the sidebar and choose **Install Composer**. LiteAMP downloads the latest stable Composer 2 release from [getcomposer.org](https://getcomposer.org/download/), verifies its checksum and release signature, and keeps one copy under `runtimes/composer` in your workspace.
2. Under **Project commands**, choose a project. The PHP badge shows which interpreter LiteAMP will use. Click it to switch builds. Apache and the databases can stay stopped.
3. Check the folder shown below the project. If your document root is `public`, `web`, `htdocs` or `public_html` and only the immediate parent has a `composer.json`, LiteAMP uses that parent. Otherwise it uses the document root.
4. Choose a shortcut or type a command, then select **Run**. The command uses that project's PHP and extensions. Switch projects while it runs and the output stays labeled with the original project and PHP version.

[![Composer showing the project, PHP version, command and output](screenshots/composer.png)](screenshots/composer.png)

| Goal | Command |
| --- | --- |
| Check which Composer and PHP versions are running | `--version` |
| Check the project manifest | `validate` |
| Install dependencies from an existing lock file | `install` |
| Add a package with a version constraint | `require "psr/log:^3.0"` |
| Preview dependency changes | `update --dry-run` |
| Run a script defined in composer.json | `run-script test` |

**Updating Composer** is separate from updating your dependencies. Use **Check for updates** at the top of the page, then choose **Update Composer** if offered. This replaces the workspace tool after verification and leaves project files alone. The `update` command in the project panel can change `composer.lock` and installed packages. Review those changes before committing them.

**Run commands only in trusted projects.** Composer scripts and plugins can execute code. The in-app runner takes [Composer arguments](https://getcomposer.org/doc/03-cli.md) directly, runs one command at a time without prompts and disables Xdebug for that command. **Stop** ends the command and its child processes. It cannot undo changes already written. Output stays in memory and older text drops off during long runs. Check copied output for sensitive data before sharing it.

For interactive prompts, choose **Open terminal**. Type the full command there, such as `composer init`. The managed `composer` command is also available in newly opened LiteAMP project terminals. Reopen a terminal after changing PHP. LiteAMP leaves your system PATH and any separate Composer installation alone.

## Connect a database

On Windows, open **Settings → Runtimes** to install MySQL, MariaDB or PostgreSQL. On macOS and Linux, install the server and matching client tools with your package manager. In **Executable paths**, select `mysqld` for MySQL 8+, `mariadbd` for MariaDB 10.6+ or `postgres` for PostgreSQL 14+.

Choose **MySQL** or **MariaDB** in **Project settings** before the first database start. You can run PostgreSQL alongside either one. Once a database has been initialized, its engine is fixed. To switch, export the SQL, create a separate project, check dialect compatibility and import the dump there.

Start the project, open **Databases** and select **Connection** for a running engine. Copy the values or use **Copy .env** and merge the relevant lines into your project's private configuration.

| Engine | Host | Default port | PHP PDO driver |
| --- | --- | --- | --- |
| MySQL or MariaDB | `127.0.0.1` | `13306` | `pdo_mysql` |
| PostgreSQL | `127.0.0.1` | `15432` | `pdo_pgsql` |

Each project has its own data directory and credentials for each engine. Credentials live in the OS credential store. On Linux, unlock a Secret Service provider before starting a database. Keep copied passwords out of source control.

**Remove** takes the project out of the list and keeps its files and data. Add the same folder again to reconnect it to its databases. Review the saved PHP version, database services and ports before adding it. Projects following the workspace default use the current port. LiteAMP also updates verified local Joomla and WordPress connections. Export the database before moving workspaces or changing runtime versions.

### Change a database port

**Settings** sets the workspace default. A project with a **Custom port** keeps that number when the default changes. Open **Project settings → Database ports** to see what the project uses. Choose **Use default** to follow the workspace setting again, or enter a separate port to run several databases at once.

For example, if Joomla expects `127.0.0.1:13306` but its project uses `13308`, choose **Use default (13306)** if that port is available. For a running database, **Save & restart** checks the new port and restarts the affected services for that project. If startup fails, LiteAMP tries to bring back the previous connection.

For Joomla and WordPress sites created with LiteAMP, a MySQL or MariaDB port change updates the verified local connection in `configuration.php` or `wp-config.php`. If the file is already out of sync, choose **Databases → Sync Joomla port** or **Sync WordPress port** and check the proposed address. LiteAMP leaves imported sites and custom connections alone. Update those applications manually using the details under **Connection**.

### Work with data

Open **Databases**, choose the engine and start it. The tools use the project's database account and the command-line clients from that server installation.

| Tab | What you can do |
| --- | --- |
| **Tables** | Filter tables and views by name, select one and page through 100 rows at a time. |
| **SQL editor** | Enter trusted SQL, choose **Run SQL**, review the project name and confirm. Take a snapshot first if you plan to change data. SQL runs directly. The editor accepts 64 KiB of text and displays up to 100 rows, with an 8 MiB client output limit. |
| **Import & export** | **Export SQL** writes schema and data to a new file. **Import SQL** replaces this project's database. Use a trusted, uncompressed UTF-8 SQL dump for the same engine. |
| **Snapshots** | Give the current database a name such as **Before plugin update**. Restore it later or delete individual snapshots. You can review saved snapshots while the database is stopped. |

![Tables and a preview of WordPress terms in MariaDB](screenshots/database.png)

An import or database restore pauses the project's web server and saves a safety snapshot. LiteAMP attempts to recover that copy if the operation fails. Close other writers before replacing data and leave the app open until it finishes. On a custom installation, check that the server's folder contains the corresponding client and dump tools. PostgreSQL needs a recent `psql` with restricted mode.

### Save and restore a site

In **Overview** or **Projects**, choose the history icon labeled **Snapshots and cloning**. You can also search for **Snapshots** with **Ctrl+K** or **⌘K**.

Choose **Snapshots** to create a recovery point for this project. Choose **Clone site** to create a separate, runnable project.

1. Choose **Snapshots → New snapshot**, enter a name and save. LiteAMP captures the configured document root, including hidden files and uploads, plus every initialized LiteAMP database for this site. It can start a stopped database temporarily. Other projects keep running.
2. Before restoring, save work in your editor and pause external writes. Check the file count and database names. Restore replaces the document root and the databases listed in that snapshot. Service settings stay as they are. LiteAMP updates verified local Joomla and WordPress connections in the restored copy to use the project's current port. Check custom and imported configurations against **Databases → Connection**.
3. Choose **Restore** and confirm. LiteAMP checks the files and SQL dumps and saves **Before site restore** first. You can restore that safety copy to undo the change.

![Full-site snapshot history with file counts and database names](screenshots/site-snapshots.png)

Keep enough free space for the snapshot, the safety copy and a temporary copy during restore. The web server pauses during copying. Large sites can take several minutes. Use separate document roots without symbolic links or junctions. If your web root is `public/`, back up any code and configuration above it separately.

Snapshots are local to the project. They can contain passwords, private keys, customer data and other sensitive files. Keep the workspace private. For an independent backup, save your source files and SQL exports separately. External databases, OS credentials, installed runtimes and the mail inbox are outside the snapshot.

### Clone a site

Open **Snapshots and cloning → Clone site**. Choose a project name, local domain and unused folder outside your other sites. Select **Create clone**. The new project starts out stopped, with its own ports and database credentials. The source keeps its domain aliases and wildcard settings. A `.git` directory inside the document root is copied too, so check the clone's Git remotes before pushing.

![Clone form with a separate local domain and destination folder](screenshots/clone.png)

**How can I tell whether a copy is progressing?** During a clone, snapshot or restore, the progress panel shows the current step, elapsed time and when LiteAMP last observed progress. During file copying, the percentage tracks the file count for that step. A large file can take a while, so watch the byte count too. Database exports show bytes written until the final size is known.

![Cloning a site with file counts, transferred bytes and the current directory](screenshots/clone-progress.png)

After copying, LiteAMP checks for new, edited or deleted files. It updates the copy without recopying unchanged files. If the site keeps changing after three checks, LiteAMP stops and identifies a path to investigate. Pause the editor, build task or log writer that is changing that path, then try again.

If nothing changes for 20 seconds, LiteAMP shows how long it has been waiting. A quiet period can occur while starting a database or waiting for a server to finish importing SQL. Keep the app open until it reports completion or an error.

LiteAMP updates the standard configuration of sites created from its Joomla and WordPress templates. The copied CMS accounts keep their passwords. WordPress gets new salts and new home and site URLs. Joomla gets a new secret and updated temporary and log paths. **Review custom settings before starting the clone**, especially for existing-folder projects. Check `.env`, hard-coded links, plugin settings, external databases, webhooks, payment providers and email delivery.

## Local domains, ports and HTTPS

Open **Project settings** from Overview. You can also choose these settings when adding a project.

| Goal | Settings | Example |
| --- | --- | --- |
| Numeric loopback address | Turn off **Auto** and leave the domain blank | `http://127.0.0.1:8080` |
| Local name with no hosts-file change | Use **Auto** or a unique `.localhost` name | `http://shop.localhost:8080` |
| Custom test domain | Choose a unique `.test` name, save and select **Map domain** under **Settings → Domains & HTTPS** | `http://shop.test:8080` |
| HTTPS on high ports | Enable **HTTPS (SSL)** and choose HTTP port 8080 and HTTPS port 8443, or other free ports above 1023 | `https://shop.localhost:8443` |
| Standard web ports | Select **Use 80 / 443** with HTTPS enabled | `https://shop.localhost` |

LiteAMP serves HTTP and HTTPS together when HTTPS is enabled. The dashboard prefers HTTPS and omits standard port numbers. On 80 and 443 a loopback listener routes named sites by HTTP hostname or TLS server name. Apache handles the certificate and PHP separately for each site. The listener closes when the last site using that port stops. Numeric addresses and higher ports connect directly to a single project. If the OS restricts ports 80 or 443, use higher ports and keep PHP running as a regular user.

Many browsers resolve [`.localhost` names](https://www.rfc-editor.org/rfc/rfc6761.html#section-6.3) directly. Some command-line clients need an explicit mapping, for example `curl --resolve shop.localhost:8080:127.0.0.1 http://shop.localhost:8080/`.

For a [`.test` name](https://www.rfc-editor.org/rfc/rfc6761.html#section-6.2), review the hosts-file entry before approving the OS prompt. The helper manages its own tagged line, which affects all users. Choose **Remove mapping** before renaming the domain or removing the project.

### Virtual hosts and wildcard subdomains

For separate codebases, give each project a unique domain and choose **Use 80 / 443**. For several addresses that should serve the same code, edit one project.

1. Open **Project settings → Domain, ports & HTTPS → Aliases & wildcard**. Select **Add alias** to add up to eight extra `.localhost` names, such as `shop.localhost`. All use the same document root, PHP build and ports.
2. To test subdomains, set a primary name such as `harbor.localhost` and enable **Wildcard subdomains**. This covers `store.harbor.localhost` and `team.harbor.localhost`. It covers one level under the primary name only. A `.test` primary can have explicit `.localhost` aliases, but the hosts file cannot map a wildcard.
3. Save and start the project. **Stop & save** stops only that project. With HTTPS enabled, its next start generates a certificate for the primary name, aliases and wildcard using the same [local authority](#one-time-https-trust).
4. Under **Projects**, expand the extra addresses below the site. Enter a subdomain label such as `store` to try a tenant. Copy the resulting URL or click it while the site is running.

LiteAMP reserves names across projects even when a project is stopped. If a CMS redirects an alias to the primary URL, check its canonical URL and allowed host settings.

[Edit aliases](screenshots/aliases.png) · [Try a subdomain](screenshots/subdomains.png)

### URL rewrites

Choose **Project settings → Domain, ports & HTTPS → URL rewrites**. The same options are available when adding a site from a template.

| Mode | Behavior |
| --- | --- |
| Workspace default | Follow the front-controller switch in **Settings → Apache**. With it enabled, missing paths go to `index.php` if present. |
| Route to index.php | Send missing paths to the document root's `index.php` even if the workspace switch is off. This file must exist when starting the site. |
| Existing files only | Serve files and directory indexes directly. Missing paths return 404. |
| Use .htaccess | Let the site's own Apache rules handle requests. There is no automatic fallback. |

**Use .htaccess only with trusted code.** This mode enables symbolic links and loads `mod_rewrite` and `mod_headers`. LiteAMP limits [Apache overrides](https://httpd.apache.org/docs/2.4/mod/core.html#allowoverridelist) to rewrite, header, redirect, error page, directory index and selected Options directives. It never creates or overwrites your rules. For a Joomla site, check that the intended rules are in `.htaccess` before turning on URL rewriting in Joomla. For WordPress, check the site's permalink rules.

[Preview the rewrite options](screenshots/rewrites.png)

### One-time HTTPS trust

1. Save the HTTPS settings. Choose **Finish setup** or **Settings → Domains & HTTPS → Review setup**.
2. Review the local certificate authority and its fingerprint. Choose **Trust authority** only if you trust this installation. A trusted authority can issue certificates that applications using that trust store accept.
3. Restart your browser if needed. Use the exact project URL. If your browser uses a separate trust store, import the public certificate under **Certificate details** and verify its SHA-256 fingerprint. Do not bypass browser certificate warnings.

The authority's signing key stays in the OS credential store. LiteAMP issues a new 30-day certificate for the exact local hostname on each HTTPS start. The public root is `certs/LiteAMP-CA.crt` in the workspace.

| Platform | Trust destination |
| --- | --- |
| Windows | Current user's trusted roots |
| macOS | Login keychain |
| Linux | Chromium NSS database. Install `certutil` from `libnss3-tools` on Ubuntu and launch Chromium once to create the database. |

Use **Remove trust** before discarding a workspace. Remove any manually imported certificates separately.

## Mail tester

Enable **Mail tester** in project settings and start the web server. Open **Mail** to inspect the sender, recipients, subject, text, HTML source and attachment names. The inbox displays HTML as text. It never executes scripts, loads remote content or forwards messages.

LiteAMP routes PHP's built-in `mail()` to its test listener in managed web requests. With the tester off, LiteAMP disables `mail()` for those requests. For frameworks with their own mail transport, use **Copy .env** in Mail to get the project's current values. The defaults are shown below.

```dotenv
MAIL_MAILER=smtp
MAIL_SCHEME=smtp
MAIL_HOST=127.0.0.1
MAIL_PORT=1025
MAIL_USERNAME=null
MAIL_PASSWORD=null
MAIL_ENCRYPTION=null
```

**Only mail routed to this listener is captured.** A worker, CLI process or separately configured provider can still send real mail. Use test data. The listener accepts local connections without authentication or TLS.

Each inbox holds up to 100 messages or 20 MiB, with a 5 MiB limit per message. Stopping a site's web server stops its capture. LiteAMP keeps live inboxes and up to four inactive inboxes in memory until you quit.

## Startup and window behavior

Changes in **Settings → General** save immediately, even with services running. The startup switches apply on your next launch. On macOS the menu bar serves as the system tray.

| Setting | Behavior |
| --- | --- |
| **Open LiteAMP when I sign in** | Launches the app for your account. After moving the app, turn this off and back on from its new location. |
| **Start project services** | Runs **Start project** for the last selection, including enabled databases and mail capture, without opening a browser. |
| **Start in the system tray** | Starts LiteAMP without loading the dashboard. Open it when you need it. It opens automatically if the tray is unavailable or service startup fails. |
| **Close to the system tray** | Under **Window behavior**, hides the window immediately on close and leaves services as they are, even when all are stopped. |

Starting services, starting hidden and closing to the tray are independent and default to off. You can also check **Always close to the system tray without asking** in the close prompt and choose **Save & hide**. Without this preference or a working tray, closing a running project asks for confirmation.

Choose **Dashboard** from the tray menu or launch LiteAMP again to return to the workspace without restarting services. Daily update checks begin when the dashboard or Quick controls first opens. **Stop & Quit** brings you back to the dashboard if you have unsaved settings. Choose **Review settings** to keep editing or **Discard & quit** to stop services and exit.

After an interrupted shutdown, a database can take time to recover. If LiteAMP is waiting for a database to shut down safely, leave it open. You can hide it in the tray. Wait for the shutdown to finish before retrying the project, quitting or installing an update.

## Runtime settings

Use **Active project** at the top of **Settings** or press **Alt+P** to switch sites. LiteAMP stays on the same tab and keeps your unsaved edits. Switching leaves running services alone. If **Start project services** is on, LiteAMP starts the last selected project on the next launch.

| What you want to change | Where to go | What changes |
| --- | --- | --- |
| Appearance, startup or tray behavior | **General** | The whole app |
| Domains, HTTPS, PHP version, services or ports | **Edit project** | Only the active project. Choose **Use default** on a custom database port to follow workspace changes again. |
| PHP extensions or Xdebug | **PHP → Extensions** or **PHP → Xdebug** | Every site using the selected PHP build. Switching projects selects that project's build. |
| Executable paths and service defaults | **Runtimes**, **Apache**, **PHP → Settings**, **MySQL / MariaDB** or **PostgreSQL** | All projects in the workspace, except where a project overrides the PHP build or a database port |

Search for a setting such as `upload` or `slow query`, or open a service in **Settings**. For workspace changes, edit as many sections as you need, stop all services, choose **Save all** and restart the projects you need. **Reset to defaults** stages changes for one service. **Revert all** discards unsaved workspace changes.

| Service | Starting values |
| --- | --- |
| Apache | 60 s timeout, 5 s keep-alive, 100 requests per connection, warning-level logs, fallback to `index.php` |
| PHP | Debug and OPcache off, 256 MB memory, 32 MB per upload, 40 MB POST, 20 files, 30 s execution, 60 s input, 1,000 input variables |
| MySQL and MariaDB | 32 connections, 28,800 s idle timeout, 32 MB InnoDB pool, 64 MB packets, slow log off, 10,000 ms threshold |
| PostgreSQL | 32 connections, 32 MB shared buffers, 4 MB work memory, 64 MB maintenance memory, no statement timeout, slow log off |

**PHP debug mode** enables full error reporting and display in LiteAMP's web server. Joomla keeps warnings in the log to protect session headers. To pause execution at a breakpoint, [enable Xdebug](#debug-with-xdebug). Leave space in the [PHP POST limit](https://www.php.net/manual/en/ini.core.php#ini.post-max-size) for multipart form data. LiteAMP sets Apache's request body limit to the same size.

Choose **Project log** in a service's settings to find the active project's log. Apache and PHP share `web/error.log`. Each database writes its own `data/slow.log` when enabled. PostgreSQL uses `-1` to disable slow logging. A threshold of `0` can record every statement. Logs may contain private data and grow quickly. Turn off diagnostics after troubleshooting.

## Manage PHP extensions

Suppose your Joomla site needs SOAP on PHP 8.5 and your shop uses PHP 8.6. Open **Settings → PHP → Extensions**, select the 8.5 build and turn on `soap`. Check the list of affected sites, then choose **Apply & restart**. The shop and your databases stay online. With no sites running, choose **Apply changes**.

- **Find a module.** Search by name or filter the list. Built-in modules always stay on. **Restore defaults** stages the original optional module selection for this build. **Revert** discards this build's pending edits, including Xdebug. OPcache stays under **PHP → Settings** for the whole workspace.
- **Check the scope.** Projects using the same PHP executable share its settings and pending edits, even if they use different paths to the same file. A separate installation has its own choices, even at the same version. You can switch versions while editing and apply each separately.
- **Recover a missing build.** If the project’s PHP executable is missing, restore the file and choose **Check again**, or select a different build explicitly. Review the path before applying extension or Xdebug changes.
- **Add a missing module.** Install it for the selected PHP build, then refresh the list. On Windows, look in the build's `ext` folder for a compatible `php_*.dll`. On macOS or Linux, use your package manager and match the CLI and PHP-FPM versions. Only load native modules you trust.

LiteAMP tests the selection with PHP before restarting affected web servers. If a restart fails it tries to restore the previous configuration. Keep the [modules required by your CMS](#create-a-project-from-a-template) enabled. PHP can start successfully even when an application dependency is missing.

LiteAMP writes its own configuration in the workspace and leaves system PHP files alone. Reopen the project's terminal and run `php -m` to inspect the current list. Template installers use the selected modules with debugging turned off.

## Debug with Xdebug

1. Open **Settings → PHP → Xdebug** and select the PHP build used by your project.
2. Enable **Step debugging**. If needed, choose **Install Xdebug** to download a verified module for supported Windows x64 thread-safe PHP 8.2–8.5 builds. For other builds, choose a compatible Xdebug 3 DLL or `xdebug.so`. On macOS and Linux you can also install Xdebug with your package manager and refresh. Check [Xdebug's downloads](https://xdebug.org/download) for compatible versions.
3. Keep **On trigger** and the default IDE port `9003`, then apply the changes. LiteAMP connects to `127.0.0.1` only. **Every request** tries to connect on each page load and can slow down requests when the IDE is closed.
4. Expand **Connect VS Code or PhpStorm**. In VS Code, install PHP Debug and use **Copy launch.json**. Merge the listener into any existing `.vscode/launch.json`, then start **Listen for Xdebug**. In PhpStorm, match the port under **Settings → PHP → Debug** and turn on **Listen for PHP Debug Connections**.
5. Select **Test connection** to check whether something is listening on the port. To verify a debugging session, set a breakpoint in the site's `index.php` and open a page with `?XDEBUG_TRIGGER=1` appended to the URL. Use `&XDEBUG_TRIGGER=1` if the URL already contains a query string. [How Xdebug triggers work](https://xdebug.org/docs/step_debug)

Turn off **Step debugging** and apply to unload Xdebug for that build. The downloaded file stays available for next time.

## Update LiteAMP

Open **About LiteAMP**. If your build has no **Check for updates** button, [install the latest version manually](#install-liteamp).

LiteAMP checks GitHub daily by default once you open the dashboard or Quick controls. When a new version is available, a banner shows the version and download size. Select **Review update** or the update notice in Quick controls to open **About LiteAMP**. You decide when to download and restart.

Choose **Remind me tomorrow** to hide the notice on both windows for 24 hours. The badge beside **About LiteAMP** stays visible. A newer release gets its own notice. To check manually or turn off **Check GitHub daily for LiteAMP updates**, open **About LiteAMP**. If an automatic check fails, LiteAMP retries in an hour.

Beta builds from 1.0.0-beta.4 can receive release candidates as well as newer betas and stable releases. Release candidates receive newer candidates and stable releases. Stable builds receive stable releases only. Drafts and unpublished tags stay hidden.

If you use beta.2 or beta.3, install beta.4 when it becomes available, restart LiteAMP, then check again for the first release candidate. You can also install a published RC manually. Back up projects and databases before upgrading.

1. Back up your databases, save or revert any pending settings and let Composer finish.
2. Select **Download & install** or **Stop services & update**. LiteAMP shows progress and lets you cancel the download. It verifies the package's signature and version before stopping services across all projects.
3. Approve any operating system prompt. After installation LiteAMP reopens with your usual startup preferences. Start any other sites you need. If the installer reports an error to LiteAMP, it tries to restore the services that were running.

App updates leave your runtime downloads and projects in place. See [an example update check](screenshots/app-updates.png) with simulated release information.

## Update the runtimes

Go to **Settings → Runtimes → Check for updates**. You can check while working and install additional Windows builds under **PHP versions**. Stop all services before changing the default runtimes. The list shows versions, download sizes, progress and provider errors. A failed check keeps the previous listing available. Check again after restarting LiteAMP to refresh it.

The Windows installer includes the app. Runtimes download separately and are shared across projects. These are the pinned Windows x64 builds used before a live update check.

| Component | Pinned build | Provider |
| --- | --- | --- |
| Apache | 2.4.72 | [Apache Lounge](https://www.apachelounge.com/download/) |
| PHP | 8.6.0, thread safe | [PHP for Windows](https://downloads.php.net/~windows/releases/releases.json) |
| MySQL | 26.10.0.1, Innovation | [Oracle MySQL Community](https://dev.mysql.com/downloads/mysql/) |
| MariaDB | 11.8.10 | [MariaDB Windows x64](https://archive.mariadb.org/mariadb-11.8.10/winx64-packages/) |
| PostgreSQL | 19.0, EDB build 4 | [EnterpriseDB](https://www.enterprisedb.com/download-postgresql-binaries) |

For Apache and MySQL, [Scoop Main](https://github.com/ScoopInstaller/Main/tree/master/bucket) helps identify releases. Downloads come from the providers. LiteAMP checks size and SHA-256, or Oracle's detached signature for newer MySQL builds. A signing-key change requires an updated LiteAMP key. The updater extracts and validates each build separately before activation. Older builds stay in `runtimes`. Use **Executable paths** to select a compatible version.

On macOS, LiteAMP checks Homebrew metadata. On Debian and Ubuntu it reads local APT candidates, so refresh package lists before checking. Make changes through the package manager on these systems.

**Back up databases before changing versions.** The Windows updater checks current and removed projects for incompatible MySQL release series or PostgreSQL major versions. If it reports a migration requirement, use a database dump and restore in a compatible new environment. LiteAMP does not automate migrations or roll back upgraded data.

## Workspace files

| Platform | Workspace directory |
| --- | --- |
| Windows | `%LOCALAPPDATA%\dev.liteamp.desktop` |
| macOS | `~/Library/Application Support/dev.liteamp.desktop` |
| Linux | `$XDG_DATA_HOME/dev.liteamp.desktop` or `~/.local/share/dev.liteamp.desktop` |

`projects.json` stores project metadata, launch preferences and settings. Each `projects/<id>` folder holds private database data and server logs. Managed runtime builds live under `runtimes`. A copy of the workspace alone omits the credentials held by the OS. Back up project source folders and export database contents separately.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| A runtime is missing | Open **Settings → Runtimes → Executable paths**. Choose absolute executable paths. Windows skips other development stacks and system PATH discovery. |
| Composer reports a missing PHP extension | Check the project's PHP badge and enable the requested extension for that build under **Settings → PHP → Extensions**. Refresh the Composer page after installing a module. |
| Composer fails verification | Use **Install Composer** to download a verified copy again. Use the workspace update button for new versions so LiteAMP can verify them. |
| Automatic startup failed | Read the dashboard message and **Logs**. Resolve the missing runtime or port conflict, then choose **Start project**. |
| MySQL won’t start after a shutdown | Give the server time to recover and retry the original port. Check which project or service owns a busy port before changing it. For a reserved port, choose an available [project database port](#change-a-database-port). Keep the existing data directory intact. |
| The database is running but Joomla or WordPress can’t connect | Compare **Databases → Connection** with the site's database host. [Check the project override or sync the CMS port](#change-a-database-port). |
| The browser opens another site | Check the selected project and its exact URL. Review the domain mapping and both web ports. |
| A framework returns 404 | Select the correct public folder and check the site's [URL rewrites](#url-rewrites). Choose **Route to index.php** for a front controller or **Use .htaccess** for trusted Apache rules. |
| A site returns 500 after enabling .htaccess | Read the Apache error log for unsupported directives or syntax errors. Switch to **Workspace default** to ignore the file while troubleshooting. |
| Uploads fail | Check both the per-file and POST limits. Save the runtime settings and restart. |
| Database connections fail | Start the engine, unlock the credential store and compare host, port and database with **Connection**. Check the CLI tools belong to the same runtime as the server. |
| No messages arrive | Check that the web server and mail tester are running. Compare your app's SMTP settings with **Mail → Copy .env**, then restart any workers using stale settings. |

## Build and test

The desktop uses Rust, Tauri 2, Svelte 5 and TypeScript. Install Node.js 24, stable Rust and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). The [desktop workflow](../.github/workflows/desktop.yml) lists the Linux build dependencies. If you use the optional workspace-local Windows Rust toolchain, run `. .\scripts\env.ps1` first in PowerShell.

From the repository root, install dependencies and run the desktop in development mode.

```sh
npm ci
npm run desktop
```

For a release executable and local checks, run the following from the same directory.

```sh
npm run check
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets -- -D warnings
npm run desktop:build
```

The Windows executable is `target/release/liteamp.exe`. Run `npm run release:check` to test release tooling and `npm run release:build` to stage a native installer and checksum in `release-output/<version>/<platform>/`. The [release guide](releases.md) covers versioning, platform builds and drafting a release.

### Optional integration tests

For database and cloning checks, use a temporary test environment with an unlocked OS credential store. Set `LITEAMP_MYSQLD`, `LITEAMP_MARIADBD` and `LITEAMP_POSTGRES` to the respective server executables. The CMS test also uses `LITEAMP_HTTPD` and `LITEAMP_PHP`. Set `LITEAMP_TEMPLATE_ARCHIVES` to a directory of cached official ZIP files for offline CMS tests.

```sh
cargo test -p liteamp-engine database_tools::tests -- --ignored --test-threads=1
cargo test -p liteamp-engine two_database_clone_restore_and_rollback -- --ignored
cargo test -p liteamp-engine cloned_cms_sites_and_recovery -- --ignored
```

Set absolute executable paths in `LITEAMP_HTTPD`, `LITEAMP_PHP`, `LITEAMP_MYSQLD` and `LITEAMP_POSTGRES`. On macOS and Linux also set `LITEAMP_FPM`. These variables can override runtime discovery for a new workspace.

| Check | Command or setup |
| --- | --- |
| Project startup, PHP through PDO, persistence, port cleanup and credential removal | `cargo test -p liteamp-engine php_persists_data -- --ignored` uses temporary projects and an unlocked OS credential store. |
| HTTPS, hostname rejection, captured PHP mail and cleanup on Windows | `cargo test -p liteamp-engine custom_https_site_delivers -- --ignored --nocapture` uses a temporary CA trusted only by the test client. |
| Two live sites, PHP switching and rollback, separate MySQL and mail ports on Windows | Set `LITEAMP_PHP_ALT` to a second thread-safe PHP build with a different version. With ports 80 and 443 available, run `cargo test -p liteamp-engine two_sites_share -- --ignored --nocapture`. |
| Virtual hosts, wildcard HTTPS certificates and host rejection | Run `cargo test -p liteamp-engine real_https_stack -- --ignored` for high ports. Set `LITEAMP_TEST_STANDARD_PORTS=1` to test on free ports 80 and 443. |
| Per-project Apache routing | Run `cargo test -p liteamp-engine live_project_rewrites -- --ignored` with Apache, PHP and the rewrite and headers modules. Optionally set `LITEAMP_JOOMLA_HTACCESS` to a trusted Joomla 6 `htaccess.txt` file to test article and API routes. |
| Extension isolation and a real Xdebug session on three Windows sites | Set `LITEAMP_PHP_ALT` to a second supported PHP 8.2–8.5 x64 thread-safe build. Run `cargo test -p liteamp-engine real_extension_profiles -- --ignored --nocapture`. The test downloads Xdebug, uses a temporary MySQL database and simulates an IDE on loopback. |
| Enable and disable modules in PHP-FPM | With `calendar.so` and `xdebug.so` available to the selected CLI, run `cargo test -p liteamp-engine real_fpm_extension_profile -- --ignored --nocapture`. |
| Legacy PHP on Windows | Set `LITEAMP_PHP` to a thread-safe PHP 5.6 or 7.x build. Run `cargo test -p liteamp-engine legacy_php_serves_default_and_custom_extensions -- --ignored` with Apache. |
| Service recovery during updates | Run `cargo test -p liteamp-engine failed_app_update_restores_only_active_services -- --ignored`. This test uses a real web server and simulates an installer error. |
| Composer installation, update and project commands | Set `LITEAMP_PHP` and run `cargo test -p liteamp-engine composer -- --include-ignored --test-threads=1`. Windows also requires a different `LITEAMP_PHP_ALT` build with SOAP available. These tests use temporary projects and fetch signed Composer releases and, on Windows, the `psr/log` package. |
| Live CMS release checks | Run `cargo test -p liteamp-engine manager::templates:: -- --ignored --skip roundtrip --skip tests::real_ --nocapture` to check both feeds, download the latest WordPress archive and verify its offline reuse in a temporary workspace. |
| Template creation and restart | With PHP 8.3 or newer, run `cargo test -p liteamp-engine manager::templates::tests::real_ -- --ignored --test-threads=2` for the PHP starter, WordPress and Joomla 5/6. Set `LITEAMP_PHP` to PHP 7.4.33 and run `cargo test -p liteamp-engine joomla3_roundtrip -- --ignored` for Joomla 3. To reuse downloads, set `LITEAMP_TEMPLATE_ARCHIVES` to a folder containing the [built-in archives](../crates/engine/src/manager/templates/catalog.rs) named `wordpress-7.2.zip`, `joomla-3.10.12.zip` and so on. |
| Windows Apache update, cancellation and activation | `cargo test -p liteamp-engine packages::tests::live_apache_update -- --ignored` downloads a real vendor archive. |
| MySQL archive signature on Windows | Set `LITEAMP_MYSQL_ZIP` to the archive path, place its `.zip.asc` signature beside it and run `cargo test -p liteamp-engine mysql_verify::`. |

### Offline provisioning on Windows x64

Place exact pinned downloads in one directory as `apache.zip`, `php.zip`, `mysql.zip` and `postgresql.zip`. Close LiteAMP. Replace both arguments below with the intended workspace path and the folder of archives. The tool skips missing ZIPs and rejects mismatched checksums.

```sh
cargo run -p liteamp-engine --example provision -- ABSOLUTE_WORKSPACE ARCHIVE_FOLDER
```
