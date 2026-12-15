// No repository secrets or real accounts are used by this check.
import {readFileSync} from "node:fs";
import {verify} from "node:crypto";
import assert from "node:assert/strict";
const {origin,expires,signature}=JSON.parse(readFileSync(new URL("service.json",import.meta.url)));
const x=Buffer.from("51b54c17f39194655136a9637c28d9531043d1b90a14dc14ec91beee7ada3966","hex").toString("base64url");
assert.match(origin,/^https:\/\/sondle-sync\.[a-z0-9-]+\.workers\.dev$/);
assert.ok(Number.isSafeInteger(expires)&&expires>Date.now()/1000);
assert.ok(verify(null,Buffer.from("sondle-sync-v1\n"+origin+"\n"+expires+"\n"),
  {format:"jwk",key:{kty:"OKP",crv:"Ed25519",x}},Buffer.from(signature,"hex")));
console.log("Service manifest and expiry verified");
if(process.argv.includes("--live")){
  async function request(path,status){
    const response=await fetch(origin+"/v1/"+path,{method:"POST",headers:{"Content-Type":"application/json"},
      body:"{}",redirect:"error",signal:AbortSignal.timeout(15000)});
    if(response.status!==status){
      const data=await response.json().catch(()=>null);
      const fault=data?.error==="Provider unavailable"?"GitHub status":
        data?.error==="Temporarily unavailable"?"Worker exception":"Unexpected response";
      throw Error(path+" status "+response.status+" ("+fault+")");
    }
    assert.equal(response.headers.get("Cache-Control"),"no-store");
    return response.json();
  }
  await request("sync",401);
  const result=await request("login",200).catch(async error=>{
    // The device-flow client ID is public. Discard any resulting codes.
    const direct=await fetch("https://github.com/login/device/code",{method:"POST",redirect:"error",
      headers:{Accept:"application/json","User-Agent":"Sondle"},
      body:new URLSearchParams({client_id:"Ov23linflgFPbZuocmiF"}),signal:AbortSignal.timeout(15000)});
    const meta=await direct.json().catch(()=>null);
    console.log("Direct GitHub device request",direct.status,meta?.device_code?"available":"unavailable");
    throw error;
  });
  assert.ok(typeof result.code==="string" && result.code.length>=20 && typeof result.display==="string" && result.expires>0);
  console.log("Anonymous sync refused and GitHub device flow available. Discarded unclaimed code.");
}
