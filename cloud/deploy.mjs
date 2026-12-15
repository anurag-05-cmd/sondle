// Run only in the deployment job against the pinned desktop checkout.
import {readFileSync,writeFileSync} from "node:fs";
import {execFileSync} from "node:child_process";
import {pathToFileURL} from "node:url";

const dbID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
export function deploy(env, cmd, template, save) {
  const {CLOUDFLARE_ACCOUNT_ID:account, CLOUDFLARE_API_TOKEN:token,
    SONDLE_GITHUB_CLIENT_ID:client, SONDLE_D1_ID:expected} = env;
  if (!token || !/^[0-9a-f]{32}$/.test(account ?? "") ||
      !/^[A-Za-z0-9_-]{12,36}$/.test(client ?? "") || env.SONDLE_FREE !== "confirmed")
    throw Error("Confirm a dedicated Free account and configure the deployment environment.");
  if (!template.includes('database_id = "REPLACE_WITH_D1_ID"') ||
      !template.includes('name = "sondle-sync"')) throw Error("Unexpected Worker template");
  const list=()=>JSON.parse(cmd(["d1","list","--json"])).filter(row=>row.name==="sondle");
  const rows=list();
  if (rows.length && (!expected || rows.length!==1 || expected!==rows[0].uuid))
    throw Error("Existing database. Verify ownership and set SONDLE_D1_ID to its UUID before migration.");
  if (!rows.length && expected) throw Error("Expected database not found. Check the account.");
  if (!rows.length) cmd(["d1","create","sondle"]);
  const id=rows.length ? rows[0].uuid : list()[0]?.uuid;
  if (!dbID.test(id ?? "")) throw Error("D1 binding not verified");
  save(template.replace("REPLACE_WITH_D1_ID",id));
  const config=["--config","release.toml"];
  cmd(["d1","migrations","apply","sondle","--local",...config]);
  cmd(["deploy","--dry-run",...config,"--var","CLIENT_ID:"+client]);
  cmd(["d1","migrations","apply","sondle","--remote",...config]);
  cmd(["deploy",...config,"--var","CLIENT_ID:"+client]);
}

if (import.meta.url===pathToFileURL(process.argv[1]).href) {
  const invoke=args=>{
    let result;
    try {
      result=execFileSync("wrangler",args,{encoding:"utf8",stdio:["ignore","pipe","inherit"]});
    } catch {
      throw Error("Wrangler failed during "+args.slice(0,2).join(" "));
    }
    if (!args.includes("--json") && args[1]!=="create") process.stdout.write(result);
    return result;
  };
  deploy(process.env,invoke,readFileSync("wrangler.toml","utf8"),t=>writeFileSync("release.toml",t,{flag:"wx"}));
}
