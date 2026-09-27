[CmdletBinding()]
param(
    # This is the supplied Debian host. Override it only for a replacement host.
    [string]$ServerHost = "95.179.186.236",

    # Leave blank to be asked at runtime. Fresh Debian cloud instances commonly
    # use root; a sudo-capable deploy user is also supported.
    [string]$SshUser,

    # Required because Caddy needs a DNS name to obtain a trusted certificate.
    [string]$Domain,

    # Optional path to the private key passed to OpenSSH.
    [string]$IdentityFile,

    # Print the target and local package only; do not open an SSH connection.
    [switch]$WhatIf
)

$ErrorActionPreference = "Stop"

function Require-Command([string]$Name) {
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        throw "Required command '$Name' was not found. Install Windows OpenSSH and bsdtar, then retry."
    }
}

if ([string]::IsNullOrWhiteSpace($Domain)) {
    $Domain = Read-Host "Public DNS name for this service (for example data.example.com)"
}
if ([string]::IsNullOrWhiteSpace($SshUser)) {
    $SshUser = Read-Host "SSH user [root]"
    if ([string]::IsNullOrWhiteSpace($SshUser)) { $SshUser = "root" }
}
if ($Domain -notmatch '^(?=.{1,253}$)([a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z]{2,63}$') {
    throw "Domain must be a normal DNS name. An IP address cannot receive Caddy's public HTTPS certificate."
}
if ($SshUser -notmatch '^[a-zA-Z_][a-zA-Z0-9_-]*$') {
    throw "SshUser contains unsupported characters."
}

Require-Command "ssh.exe"
Require-Command "scp.exe"
Require-Command "tar.exe"

$projectDir = Split-Path -Parent $PSScriptRoot
$repositoryDir = Split-Path -Parent $projectDir
$archive = Join-Path ([System.IO.Path]::GetTempPath()) "global-data-service-$([guid]::NewGuid().ToString('N')).tar.gz"
$target = "$SshUser@$ServerHost"
$remoteArchive = "/tmp/global-data-service.tar.gz"

try {
    Write-Host "Packaging global-data-service for $target..."
    Push-Location $repositoryDir
    try {
        & tar.exe --exclude=global-data-service/.env --exclude=global-data-service/target -czf $archive global-data-service
        if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE." }
    }
    finally { Pop-Location }

    if ($WhatIf) {
        Write-Host "WhatIf: would upload $archive to $target and deploy it at /opt/global-data-service."
        return
    }

    $sshArgs = @()
    if ($IdentityFile) {
        $resolvedKey = (Resolve-Path -LiteralPath $IdentityFile).Path
        $sshArgs += "-i", $resolvedKey
    }

    Write-Host "Uploading to $target..."
    & scp.exe @sshArgs $archive "${target}:$remoteArchive"
    if ($LASTEXITCODE -ne 0) { throw "scp failed with exit code $LASTEXITCODE." }

    # The .env file stays on the server and is never included in the archive.
    # Random hex values avoid URL-escaping problems in PostgreSQL's URL.
    $remoteScript = @'
set -eu
deploy_dir=/opt/global-data-service
archive=__ARCHIVE__
domain=__DOMAIN__

if ! command -v docker >/dev/null 2>&1 || ! docker compose version >/dev/null 2>&1; then
  echo "Docker Engine with the Compose plugin is required on this host." >&2
  exit 1
fi

install -d -m 0755 /opt
tar -xzf "$archive" -C /opt
rm -f "$archive"
cd "$deploy_dir"

if [ ! -f .env ]; then
  db_password=$(openssl rand -hex 32)
  jwt_secret=$(openssl rand -hex 48)
  umask 077
  cat > .env <<EOF
POSTGRES_PASSWORD=$db_password
DATABASE_URL=postgres://global_data:$db_password@db:5432/global_data
JWT_SECRET=$jwt_secret
APP_DOMAIN=$domain
ALLOWED_ORIGINS=https://$domain
RUST_LOG=global_data_service=info,tower_http=info
EOF
  echo "Created $deploy_dir/.env with fresh server-side secrets."
else
  echo "Keeping existing $deploy_dir/.env."
fi

docker compose up -d --build --remove-orphans
docker compose ps
echo "Deployment complete. Once public DNS for $domain points here, check: https://$domain/health"
'@
    $remoteScript = $remoteScript.Replace("__ARCHIVE__", $remoteArchive).Replace("__DOMAIN__", $Domain.ToLowerInvariant())
    $encodedScript = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($remoteScript))

    Write-Host "Deploying on $target..."
    & ssh.exe @sshArgs $target "printf '%s' '$encodedScript' | base64 -d | bash"
    if ($LASTEXITCODE -ne 0) { throw "Remote deployment failed with exit code $LASTEXITCODE." }
}
finally {
    Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue
}
