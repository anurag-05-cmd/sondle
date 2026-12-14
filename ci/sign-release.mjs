import {createHash,createPrivateKey,createPublicKey,sign,verify} from "node:crypto";
import {readFileSync,writeFileSync} from "node:fs";
import {pathToFileURL} from "node:url";

export function envelope(bytes,version,pem,pin){
  if(!/^\d+\.\d+\.\d+(-[a-zA-Z0-9.-]+)?$/.test(version)) throw Error("Invalid version");
  const privateKey=createPrivateKey(pem);
  const pub=createPublicKey(privateKey);
  if(pub.asymmetricKeyType!=="ed25519" || Buffer.from(pub.export({format:"jwk"}).x,"base64url").toString("hex")!==pin)
    throw Error("Signing key mismatch");
  const sha256=createHash("sha256").update(bytes).digest("hex");
  const body=Buffer.from("sondle-windows-x64\n"+version+"\n"+bytes.length+"\n"+sha256+"\n");
  const signature=sign(null,body,privateKey);
  if(!verify(null,body,pub,signature)) throw Error("Invalid signature");
  return {version,size:bytes.length,sha256,signature:signature.toString("hex")};
}

if(import.meta.url===pathToFileURL(process.argv[1]).href){
  const [file,tag,manifest]=process.argv.slice(2);
  const version=readFileSync(manifest,"utf8").match(/^version = "([^"]+)"/m)?.[1];
  if(tag!=="v"+version)throw Error("Update tag must match Studio version");
  const row=envelope(readFileSync(file),version,process.env.SONDLE_SIGNING_KEY,process.env.SONDLE_UPDATE_KEY);
  writeFileSync("sondle-update.json",JSON.stringify(row),{flag:"wx"});
}
