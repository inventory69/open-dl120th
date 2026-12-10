# Install (or with -Remove: remove) the driver package for the logger, for every
# USB port. Needs administrator rights; the setup runs this.
#
# Windows takes only signed driver packages. This one holds no code, just the
# assignment of the logger to Windows' own WinUSB driver, so it is signed here
# with a certificate that exists only while this script runs: once the package
# is in the driver store, Windows no longer needs the certificate.
param([switch]$Remove)
$ErrorActionPreference = 'Stop'

$inf = Join-Path $PSScriptRoot 'dl120th.inf'
# Windows keeps installed packages as oemNN.inf
$installed = @(Get-ChildItem "$env:SystemRoot\INF\oem*.inf" |
        Where-Object { Select-String -Path $_ -Pattern '^CatalogFile = dl120th\.cat' -Quiet })
$current = @($installed | Where-Object { (Get-FileHash $_).Hash -eq (Get-FileHash $inf).Hash })

if (-not $Remove -and -not $current) {
    $work = Join-Path $env:SystemRoot "Temp\dl120th-$([guid]::NewGuid())"
    New-Item -ItemType Directory $work | Out-Null
    $cert = $null
    try {
        Copy-Item $inf $work
        $cat = Join-Path $work 'dl120th.cat'
        New-FileCatalog -Path (Join-Path $work 'dl120th.inf') -CatalogFilePath $cat -CatalogVersion 2.0 | Out-Null
        $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=dl120th driver package' `
            -CertStoreLocation Cert:\LocalMachine\My -KeyExportPolicy NonExportable
        foreach ($name in 'Root', 'TrustedPublisher') {
            $store = Get-Item "Cert:\LocalMachine\$name"
            $store.Open('ReadWrite')
            $store.Add($cert)
            $store.Close()
        }
        $signature = Set-AuthenticodeSignature $cat $cert -HashAlgorithm SHA256
        if ($signature.Status -ne 'Valid') { throw "signing failed: $($signature.StatusMessage)" }
        pnputil /add-driver (Join-Path $work 'dl120th.inf') /install
        # 259: installed, but no logger is plugged in; 3010: after a restart
        if ($LASTEXITCODE -notin 0, 259, 3010) { throw "pnputil failed with code $LASTEXITCODE" }
    } finally {
        if ($cert) {
            Remove-Item "Cert:\LocalMachine\My\$($cert.Thumbprint)" -DeleteKey
            # New-SelfSignedCertificate puts a copy into the CA store
            foreach ($name in 'Root', 'TrustedPublisher', 'CA') {
                Remove-Item "Cert:\LocalMachine\$name\$($cert.Thumbprint)" -ErrorAction SilentlyContinue
            }
        }
        Remove-Item $work -Recurse -Force
    }
}

# packages of earlier versions, or all of them
foreach ($old in $installed | Where-Object { $Remove -or $_.Name -notin $current.Name }) {
    pnputil /delete-driver $old.Name /uninstall /force
}
exit 0
