# Run from the reviewed checkout. Private material never goes in argv or files as plaintext.
param([switch]$Initialize, [string]$Digest, [long]$Size, [string]$SyncOrigin)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Security
$root = Split-Path $PSScriptRoot
$keyPath = Join-Path (Split-Path $root) 'Sondle-ed25519.dpapi'
$pinPath = Join-Path $root 'prototypes/studio-slint/publisher.hex'
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser
Push-Location $root
try {
    if ($Initialize) {
        if ((Test-Path $keyPath) -or (Test-Path $pinPath)) { throw 'Publisher already configured' }
        $pair = node --input-type=module -e '
          import {generateKeyPairSync} from "node:crypto";
          const {privateKey,publicKey}=generateKeyPairSync("ed25519");
          console.log(Buffer.from(publicKey.export({format:"jwk"}).x,"base64url").toString("hex"));
          console.log(privateKey.export({type:"pkcs8",format:"der"}).toString("base64"));'
        if ($LASTEXITCODE -or $pair.Count -ne 2 -or $pair[0] -cnotmatch '^[a-f0-9]{64}$') { throw 'Key generation failed' }
        $secret = [Convert]::FromBase64String($pair[1])
        $sealed = [Security.Cryptography.ProtectedData]::Protect($secret,$null,$scope)
        $stream = [IO.File]::Open($keyPath,[IO.FileMode]::CreateNew)
        try { $stream.Write($sealed,0,$sealed.Length) } finally { $stream.Dispose() }
        [IO.File]::WriteAllText($pinPath,$pair[0])
        return
    }
    if ($SyncOrigin) {
        if ($SyncOrigin -cnotmatch '^https://sondle-sync\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.workers\.dev$' -or $Digest) { throw 'Expected Sondle Worker origin only' }
        $secret = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath),$null,$scope)
        [Convert]::ToBase64String($secret) | node --input-type=module -e '
            import {signService} from "./ci/sign-release.mjs";
            import {readFileSync} from "node:fs";
            const key={type:"pkcs8",format:"der",key:Buffer.from(readFileSync(0,"ascii").trim(),"base64")};
            const pin=readFileSync("prototypes/studio-slint/publisher.hex","ascii").trim();
            console.log(JSON.stringify(signService(process.argv[1],key,pin)));' $SyncOrigin
        if ($LASTEXITCODE) { throw 'Service signing failed' }
        return
    }
    if ($Digest -cnotmatch '^[0-9a-f]{64}$' -or $Size -lt 1) { throw 'Expected verified GitHub player SHA-256 and byte size' }
    $secret = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath),$null,$scope)
    [Convert]::ToBase64String($secret) | node --input-type=module -e '
        import {signDigest} from "./ci/sign-release.mjs";
        import {readFileSync} from "node:fs";
        const base="prototypes/studio-slint/";
        const version=readFileSync(base+"Cargo.toml","utf8").match(/^version = "([^"]+)"/m)[1];
        if(!/^\d+\.\d+\.\d+(?:-preview\.[1-9]\d*)?$/.test(version)) throw Error("Expected stable or preview version");
        const key={type:"pkcs8",format:"der",key:Buffer.from(readFileSync(0,"ascii").trim(),"base64")};
        const [digest,size]=process.argv.slice(1);
        console.log(JSON.stringify(signDigest(digest,Number(size),version,key,readFileSync(base+"publisher.hex","ascii").trim())));' $Digest $Size
    if ($LASTEXITCODE) { throw 'Signing failed' }
} finally {
    if ($secret) { [Array]::Clear($secret,0,$secret.Length) }
    $pair=$null
    Pop-Location
}
