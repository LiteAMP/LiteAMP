<?php
// Invoked once from outside a freshly extracted WordPress document root.
if (PHP_SAPI !== 'cli') {
    exit(1);
}

// Core can print diagnostics and even call exit() on a database error. Only
// report a fixed stage name to LiteAMP. Never log input, SQL or exceptions.
ini_set('display_errors', '0');
ini_set('log_errors', '0');
ini_set('error_log', PHP_OS_FAMILY === 'Windows' ? 'NUL' : '/dev/null');
ini_set('zend.exception_ignore_args', '1');
ob_start(static function () { return ''; });
$liteampFailure = 'Invalid WordPress setup input.';
register_shutdown_function(static function () use (&$liteampFailure) {
    if ($liteampFailure !== null) {
        fwrite(STDERR, $liteampFailure . "\n");
        exit(1);
    }
});

try {
    $liteamp = json_decode(stream_get_contents(STDIN, 65536), true, 12, JSON_THROW_ON_ERROR);
    foreach (['root', 'title', 'url', 'admin', 'email', 'password'] as $field) {
        if (!is_string($liteamp[$field] ?? null) || trim($liteamp[$field]) === '') {
            exit(1);
        }
    }
    if (realpath($liteamp['root']) !== realpath('.') || !is_file('wp-load.php')
        || !is_file('wp-settings.php') || !is_file('wp-admin/includes/upgrade.php')) {
        exit(1);
    }
    $db = $liteamp['db'];
    if (($db['host'] ?? null) !== '127.0.0.1' || !is_int($db['port'] ?? null)
        || $db['port'] < 1024 || $db['port'] > 65535
        || !preg_match('/\A[A-Za-z0-9_]{1,64}\z/', $db['database'])
        || !preg_match('/\A[A-Za-z0-9_]{1,32}\z/', $db['user'])
        || !is_string($db['password']) || $db['password'] === '') {
        exit(1);
    }
    $localName = '/\A(?:127\.0\.0\.1|(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:localhost|test))\z/';
    $origin = parse_url($liteamp['url']);
    $host = $origin['host'] ?? '';
    $scheme = $origin['scheme'] ?? '';
    $port = $origin['port'] ?? ($scheme === 'https' ? 443 : 80);
    $authority = $host . (isset($origin['port']) ? ':' . $port : '');
    if (!in_array($scheme, ['http', 'https'], true) || !preg_match($localName, $host)
        || strlen($host) > 253 || $port < 1 || $liteamp['url'] !== "$scheme://$authority") {
        exit(1);
    }

    $liteampFailure = 'WordPress requires PHP with the mysqli extension.';
    if (!extension_loaded('mysqli')) {
        exit(1);
    }
    // Refuse a populated schema before loading any plugins or installing tables.
    $liteampFailure = 'Could not connect to the project MySQL database.';
    mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
    $connection = mysqli_init();
    $connection->options(MYSQLI_OPT_CONNECT_TIMEOUT, 5);
    $connection->real_connect($db['host'], $db['user'], $db['password'], $db['database'], $db['port']);
    $tables = $connection->query('SHOW TABLES');
    $liteampFailure = 'WordPress requires an empty project database.';
    if ($tables->num_rows !== 0) {
        exit(1);
    }
    $connection->close();

    $liteampFailure = 'Could not create a new wp-config.php.';
    $constants = [
        'DB_NAME' => $db['database'],
        'DB_USER' => $db['user'],
        'DB_PASSWORD' => $db['password'],
        'DB_HOST' => '127.0.0.1:' . $db['port'],
        'DB_CHARSET' => 'utf8mb4',
        'DB_COLLATE' => '',
        'WP_ENVIRONMENT_TYPE' => 'local',
        'WP_DEBUG' => false,
    ];
    foreach (['AUTH', 'SECURE_AUTH', 'LOGGED_IN', 'NONCE'] as $purpose) {
        $constants[$purpose . '_KEY'] = bin2hex(random_bytes(32));
        $constants[$purpose . '_SALT'] = bin2hex(random_bytes(32));
    }
    $config = "<?php\n// Generated for the local LiteAMP project.\n";
    foreach ($constants as $key => $value) {
        $config .= "define('$key', " . var_export($value, true) . ");\n";
    }
    $config .= '$liteampUrl = ' . var_export($liteamp['url'], true) . ";\n";
    $config .= '$liteampHostPattern = ' . var_export($localName, true) . ";\n";
    $config .= <<<'CONFIG'
$table_prefix = 'wp_';

// Apache's strict virtual host supplies the project name and port. Never use
// forwarded headers. CLI tools fall back to the original installation URL.
if (PHP_SAPI !== 'cli') {
    $liteampName = strtolower($_SERVER['SERVER_NAME'] ?? '');
    $liteampPort = filter_var($_SERVER['SERVER_PORT'] ?? null, FILTER_VALIDATE_INT);
    $liteampSecure = in_array(strtolower($_SERVER['HTTPS'] ?? ''), ['on', '1'], true);
    if (!preg_match($liteampHostPattern, $liteampName) || strlen($liteampName) > 253
        || $liteampPort < 1 || $liteampPort > 65535) {
        http_response_code(400);
        exit;
    }
    $liteampUrl = ($liteampSecure ? 'https://' : 'http://') . $liteampName;
    if ($liteampPort !== ($liteampSecure ? 443 : 80)) {
        $liteampUrl .= ':' . $liteampPort;
    }
}
define('WP_HOME', $liteampUrl);
define('WP_SITEURL', $liteampUrl);
unset($liteampUrl, $liteampHostPattern, $liteampName, $liteampPort, $liteampSecure);

// WordPress uses PHP mail() when LiteAMP configures its local mail tester.
// Suppress the install email and fail closed outside that PHP environment.
$GLOBALS['wp_filter']['pre_wp_mail'][PHP_INT_MAX][] = [
    'accepted_args' => 1,
    'function' => static function ($result) {
        if (defined('WP_INSTALLING') && WP_INSTALLING) {
            return true;
        }
        if (PHP_SAPI === 'cli' || !function_exists('mail')) {
            return false;
        }
        $path = trim(ini_get('sendmail_path'));
        if (PHP_OS_FAMILY === 'Windows') {
            $port = (int) ini_get('smtp_port');
            $local = $path === '' && ini_get('SMTP') === '127.0.0.1' && $port >= 1024 && $port <= 65535;
        } else {
            $local = preg_match('~/sendmail --liteamp-sendmail [0-9]{4,5}\z~', $path);
        }
        return $local ? $result : false;
    },
];

if (!defined('ABSPATH')) {
    define('ABSPATH', __DIR__ . '/');
}
require_once ABSPATH . 'wp-settings.php';
CONFIG;
    $mask = umask(0077);
    $file = fopen('wp-config.php', 'xb');
    umask($mask);
    if (!$file || fwrite($file, $config) !== strlen($config) || !fclose($file)) {
        exit(1);
    }
    unset($db, $config, $constants, $liteamp['db']);

    $liteampFailure = 'WordPress could not load. Check PHP and MySQL compatibility.';
    $_SERVER['HTTP_HOST'] = $authority;
    $_SERVER['SERVER_NAME'] = $host;
    $_SERVER['SERVER_PORT'] = (string) $port;
    $_SERVER['HTTPS'] = $scheme === 'https' ? 'on' : 'off';
    $_SERVER['REQUEST_METHOD'] = 'GET';
    $_SERVER['REMOTE_ADDR'] = $_SERVER['SERVER_ADDR'] = '127.0.0.1';
    $_SERVER['SCRIPT_NAME'] = $_SERVER['PHP_SELF'] = $_SERVER['REQUEST_URI'] = '/wp-admin/install.php';
    $_SERVER['SCRIPT_FILENAME'] = getcwd() . $_SERVER['SCRIPT_NAME'];
    define('WP_INSTALLING', true);
    define('WP_DISABLE_FATAL_ERROR_HANDLER', true);
    define('DISABLE_WP_CRON', true);
    define('WP_HTTP_BLOCK_EXTERNAL', true);
    // Even core's pretty-permalink loopback probe must wait until Apache starts.
    $GLOBALS['wp_filter']['pre_http_request'][PHP_INT_MAX][] = [
        'accepted_args' => 0,
        'function' => static function () { return new WP_Error('liteamp_install_offline'); },
    ];
    require getcwd() . '/wp-load.php';
    require_once ABSPATH . 'wp-admin/includes/upgrade.php';
    if ($wp_version !== $liteamp['version']) {
        exit(1);
    }

    $liteampFailure = 'Invalid WordPress administrator name, email or password.';
    $liteampPassword = wp_slash($liteamp['password']);
    if (!validate_username($liteamp['admin']) || strlen($liteamp['admin']) > 60
        || !is_email($liteamp['email']) || strlen($liteamp['email']) > 100
        || empty($liteampPassword) || strlen($liteampPassword) > 4096
        || trim($liteampPassword) !== $liteampPassword) {
        exit(1);
    }
    // Match wp-admin/install.php and wp_signon() for passwords containing
    // quotes or backslashes. Core hashes the slashed form submitted on login.
    $liteampFailure = 'WordPress could not initialize its database tables.';
    $liteampResult = wp_install($liteamp['title'], $liteamp['admin'], $liteamp['email'], false, '', $liteampPassword);
    $liteampFailure = 'WordPress administrator verification failed.';
    $liteampUser = wp_authenticate($liteamp['admin'], $liteampPassword);
    if (!($liteampUser instanceof WP_User) || $liteampUser->ID !== (int) $liteampResult['user_id']
        || $liteampUser->user_email !== $liteamp['email'] || !user_can($liteampUser, 'manage_options')
        || !is_blog_installed() || $liteampResult['url'] !== $liteamp['url']) {
        exit(1);
    }
    $liteampFailure = null;
    fwrite(STDOUT, "LITEAMP_OK\n");
} catch (Throwable $ignored) {
    exit(1);
}
