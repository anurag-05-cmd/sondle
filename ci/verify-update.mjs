import {createPublicKey, verify} from "node:crypto";
import {readFileSync} from "node:fs";

const pin = "51b54c17f39194655136a9637c28d9531043d1b90a14dc14ec91beee7ada3966";
const key = createPublicKey({format:"jwk",key:{
    kty:"OKP", crv:"Ed25519", x:Buffer.from(pin,"hex").toString("base64url")
}});
const {version,size,sha256,signature} = JSON.parse(readFileSync(0,"ascii"));
const message = Buffer.from("sondle-windows-x64\n"+version+"\n"+size+"\n"+sha256+"\n");
if (!verify(null,message,key,Buffer.from(signature,"hex"))) process.exitCode = 1;
