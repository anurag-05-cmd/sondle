import {createHash,createPrivateKey,createPublicKey,sign,verify} from "node:crypto";
import {readFileSync,writeFileSync} from "node:fs";
import {pathToFileURL} from "node:url";

export function envelope(bytes,version,pem,pin){
  return signDigest(createHash("sha256").update(bytes).digest("hex"),bytes.length,version,pem,pin);
}

export function signService(origin,pem,pin){
  const privateKey=createPrivateKey(pem);
  const pub=createPublicKey(privateKey);
  if(pub.asymmetricKeyType!=="ed25519" || Buffer.from(pub.export({format:"jwk"}).x,"base64url").toString("hex")!==pin)
    throw Error("Signing key mismatch");
  if(!/^https:\/\/sondle-sync\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.workers\.dev$/.test(origin))
    throw Error("Unexpected sync address");
  const expires=Math.floor(Date.now()/1000)+365*86400;
  const signature=sign(null,Buffer.from("sondle-sync-v1\n"+origin+"\n"+expires+"\n"),privateKey);
  return {origin,expires,signature:signature.toString("hex")};
}

export function signDigest(sha256,size,version,pem,pin){
  if(!/^[0-9a-f]{64}$/.test(sha256) || !Number.isSafeInteger(size) || size<1 || size>96*1024*1024
    || !/^\d+\.\d+\.\d+(-[a-zA-Z0-9.-]+)?$/.test(version)) throw Error("Invalid release metadata");
  const privateKey=createPrivateKey(pem);
  const pub=createPublicKey(privateKey);
  if(pub.asymmetricKeyType!=="ed25519" || Buffer.from(pub.export({format:"jwk"}).x,"base64url").toString("hex")!==pin)
    throw Error("Signing key mismatch");
  const body=Buffer.from("sondle-windows-x64\n"+version+"\n"+size+"\n"+sha256+"\n");
  const signature=sign(null,body,privateKey);
  if(!verify(null,body,pub,signature)) throw Error("Invalid signature");
  return {version,size,sha256,signature:signature.toString("hex")};
}

if(import.meta.url===pathToFileURL(process.argv[1]).href){
  const [file,tag,manifest]=process.argv.slice(2);
  const version=readFileSync(manifest,"utf8").match(/^version = "([^"]+)"/m)?.[1];
  if(tag!=="v"+version)throw Error("Update tag must match Studio version");
  const row=envelope(readFileSync(file),version,process.env.SONDLE_SIGNING_KEY,process.env.SONDLE_UPDATE_KEY);
  writeFileSync("sondle-update.json",JSON.stringify(row),{flag:"wx"});
}
