<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Welcome to LiteAMP</title>
<style>
body{margin:0;background:#f7f7fe;color:#1c1c31;font:16px/1.6 system-ui,sans-serif}
main{max-width:620px;margin:12vh auto;padding:32px}header{color:#663fec;font-weight:720}
h1{font-size:clamp(28px,5vw,44px);letter-spacing:-.05em;line-height:1.15;margin:20px 0}
article{padding:18px 25px;border:1px solid #e2e1ea;border-radius:16px;background:white}
dl{display:grid;grid-template-columns:1fr 1fr;gap:10px}dt,p{color:#5a6071}
dd{margin:0;font-weight:600;text-align:right}code{color:#613be0;overflow-wrap:anywhere}
</style>
<main>
 <header>LiteAMP &nbsp; / &nbsp; Local development</header>
 <h1>Your PHP site is running.</h1>
 <article>
  <dl>
   <dt>Web server</dt><dd>Apache</dd>
   <dt>PHP version</dt><dd><?= htmlspecialchars(PHP_VERSION) ?></dd>
   <dt>MySQL driver</dt><dd><?= extension_loaded('pdo_mysql') ? 'Available' : 'Missing' ?></dd>
   <dt>PostgreSQL driver</dt><dd><?= extension_loaded('pdo_pgsql') ? 'Available' : 'Missing' ?></dd>
  </dl>
 </article>
 <p>Edit <code>index.php</code> in the Welcome project and refresh this page, or choose <strong>Add project</strong> in LiteAMP to run your own code.</p>
 <p>For a database connection, start an engine in LiteAMP and open its connection details.</p>
</main>
</html>
