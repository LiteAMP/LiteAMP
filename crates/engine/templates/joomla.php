<?php
// Only run against the new, verified Joomla package before the site is served.
// Use Joomla's CLI command in process so passwords never appear in OS arguments.
declare(strict_types=1);

use Joomla\CMS\Factory;
use Joomla\CMS\Installation\Application\CliInstallationApplication;
use Joomla\CMS\Language\LanguageFactoryInterface;
use Joomla\CMS\User\UserHelper;
use Joomla\Event\DispatcherInterface;
use Joomla\Registry\Registry;
use Psr\Log\NullLogger;
use Symfony\Component\Console\Input\ArrayInput;
use Symfony\Component\Console\Output\NullOutput;

if (PHP_SAPI !== 'cli') {
    exit(1);
}

ini_set('display_errors', '0');
ini_set('log_errors', '0');
ini_set('error_log', PHP_OS_FAMILY === 'Windows' ? 'NUL' : '/dev/null');
ini_set('zend.exception_ignore_args', '1');
umask(0077);
ob_start(static fn(string $text): string => '');

$failure = 'Joomla requires PHP 8.3 or later with MySQLi, XML, mbstring and zlib.';
register_shutdown_function(static function () use (&$failure): void {
    if ($failure !== null) {
        fwrite(STDERR, $failure . PHP_EOL);
        exit(1);
    }
});
try {
    if (PHP_VERSION_ID < 80300 || !function_exists('parse_ini_file')
        || array_diff(['mysqli', 'xml', 'SimpleXML', 'mbstring', 'zlib'], get_loaded_extensions())) {
        throw new RuntimeException();
    }
    $failure = 'Invalid Joomla installation settings.';
    $site = json_decode(stream_get_contents(STDIN, 65536), true, 16, JSON_THROW_ON_ERROR);
    $db = $site['db'];
    $smtp = $site['smtpPort'];
    if ($db['host'] !== '127.0.0.1' || !is_int($db['port']) || $db['port'] < 1024 || $db['port'] > 65535
        || !preg_match('/\A[a-z0-9_]{1,32}\z/', $db['user'])
        || !preg_match('/\A[a-z0-9_]{1,64}\z/', $db['database'])
        || !is_string($db['password']) || $db['password'] === ''
        || !is_string($site['title']) || trim($site['title']) === ''
        || !is_int($smtp) || ($smtp !== 0 && ($smtp < 1024 || $smtp > 65535))) {
        throw new RuntimeException();
    }
    $failure = 'Check the Joomla administrator name, email and password. Use a password of 12 to 72 bytes.';
    if (!filter_var($site['email'], FILTER_VALIDATE_EMAIL) || !is_string($site['admin'])
        || mb_strlen($site['admin']) < 2 || mb_strlen($site['admin']) > 30
        || strlen($site['password']) < 12 || strlen($site['password']) > 72
        || trim($site['password']) !== $site['password']) {
        throw new RuntimeException();
    }

    $failure = 'Joomla needs a fresh, writable full package.';
    $root = getcwd();
    $install = $root . DIRECTORY_SEPARATOR . 'installation';
    $configuration = $root . DIRECTORY_SEPARATOR . 'configuration.php';
    if (!$root || dirname($root) === $root || realpath($site['root']) !== $root
        || realpath($install) !== $install || is_link($install) || !is_writable($root)
        || file_exists($configuration) || is_link($configuration)
        || !is_file($install . '/joomla.php') || !is_file($root . '/libraries/vendor/autoload.php')) {
        throw new RuntimeException();
    }

    // Bootstrap the command as in Joomla 6 installation/includes/cli.php.
    define('_JEXEC', 1);
    define('_JCLI_INSTALLATION', 1);
    define('JOOMLA_MINIMUM_PHP', '8.3.0');
    define('JPATH_BASE', $install);
    $_SERVER['argv'] ??= [__FILE__];
    require $install . '/includes/defines.php';
    require $install . '/includes/framework.php';
    JLoader::registerNamespace('Joomla\\CMS\\Installation', JPATH_INSTALLATION . '/src', false, false);

    $failure = 'Could not initialize the Joomla CLI installer.';
    $container = Factory::getContainer();
    foreach (['session', 'JSession', Joomla\CMS\Session\Session::class,
              Joomla\Session\Session::class, Joomla\Session\SessionInterface::class] as $alias) {
        $container->alias($alias, 'session.cli');
    }
    $prefix = 'j' . bin2hex(random_bytes(3)) . '_';
    $host = '127.0.0.1:' . $db['port'];
    $input = new ArrayInput([
        'command' => 'install',
        '--site-name' => $site['title'],
        '--admin-user' => $site['admin'],
        '--admin-username' => $site['admin'],
        '--admin-email' => $site['email'],
        '--admin-password' => $site['password'],
        '--db-type' => 'mysqli',
        '--db-host' => $host,
        '--db-user' => $db['user'],
        '--db-pass' => $db['password'],
        '--db-name' => $db['database'],
        '--db-prefix' => $prefix,
        '--db-encryption' => '0',
        '--public-folder' => '',
    ]);
    $input->setInteractive(false);
    $output = new NullOutput();
    $language = $container->get(LanguageFactoryInterface::class)->createLanguage('en-GB', false);
    $app = new CliInstallationApplication($input, $output, $container->get('config'), $language);
    $app->setDispatcher($container->get(DispatcherInterface::class));
    $app->setLogger(new NullLogger());
    $app->setSession($container->get('session.cli'));
    Factory::$application = $app;
    $command = $app->getCommand('install');

    $failure = 'Joomla needs an empty, accessible project database.';
    $sql = mysqli_init();
    $sql->options(MYSQLI_OPT_CONNECT_TIMEOUT, 5);
    $sql->real_connect('127.0.0.1', $db['user'], $db['password'], $db['database'], $db['port']);
    $sql->set_charset('utf8mb4');
    if ($sql->query('SHOW TABLES')->num_rows !== 0) {
        throw new RuntimeException();
    }

    // The official stable release command creates and populates the schema,
    // creates the Super User, writes configuration.php and removes installation/.
    $failure = 'Joomla setup failed. Check PHP extensions, admin settings and MySQL permissions.';
    if ($command->execute($input, $output) !== 0 || !is_file($configuration) || file_exists($install)) {
        throw new RuntimeException();
    }
    $failure = 'Could not verify the Joomla Super User.';
    $admin = $sql->execute_query(
        "SELECT u.password FROM {$prefix}users u JOIN {$prefix}user_usergroup_map g ON u.id=g.user_id
         WHERE u.username=? AND u.email=? AND u.block=0 AND g.group_id=8",
        [$site['admin'], $site['email']]
    )->fetch_assoc();
    if (!$admin || !UserHelper::verifyPassword($site['password'], $admin['password'])) {
        throw new RuntimeException();
    }
    $sql->close();

    $failure = 'Could not configure Joomla for the local site and mail tester.';
    require $configuration;
    $config = new JConfig();
    if ($config->dbtype !== 'mysqli' || $config->host !== $host || $config->dbprefix !== $prefix) {
        throw new RuntimeException();
    }
    // Joomla detects the actual URL, including HTTPS and future port/domain changes.
    $config->live_site = '';
    // Use Joomla's built-in PHP transport. LiteAMP configures it on every
    // start, so changing SMTP ports never delivers to a previous listener.
    $config->mailer = 'mail';
    $config->smtphost = '127.0.0.1';
    $config->smtpport = $smtp ?: 1025;
    $config->smtpsecure = 'none';
    $config->smtpauth = false;
    $config->sendmail = '';
    $source = (new Registry($config))->toString('PHP', ['class' => 'JConfig', 'closingtag' => false]);
    if (!str_ends_with($source, '}')) {
        throw new RuntimeException();
    }
    $source = substr($source, 0, -1) . <<<'CONFIG'

    // LiteAMP local mail safeguard. Joomla may regenerate this file on
    // settings changes, leaving PHP's own mail transport checks in effect.
    public function __construct()
    {
        $this->mailonline = false;
        if (PHP_SAPI === 'cli' || !function_exists('mail')) {
            return;
        }
        $path = trim(ini_get('sendmail_path'));
        if (PHP_OS_FAMILY === 'Windows') {
            $port = (int) ini_get('smtp_port');
            $this->mailonline = $path === '' && ini_get('SMTP') === '127.0.0.1'
                && $port >= 1024 && $port <= 65535;
        } else {
            $this->mailonline = (bool) preg_match('~/sendmail --liteamp-sendmail [0-9]{4,5}\z~', $path);
        }
    }
}
CONFIG;
    if (file_put_contents($configuration, $source, LOCK_EX) !== strlen($source)) {
        throw new RuntimeException();
    }
} catch (Throwable) {
    exit(1);
}
$failure = null;
fwrite(STDOUT, 'LITEAMP_OK' . PHP_EOL);
