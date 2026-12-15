// Stateless GitHub device flow. Never accept a provider access token from a client.
const json = (value, status = 200) => Response.json(value, {
  status, headers: { "Cache-Control": "no-store" },
});
const bad = () => json({error:"Invalid request"}, 400);
const hex = bytes => Array.from(new Uint8Array(bytes), n => n.toString(16).padStart(2,"0")).join("");
const utf8 = new TextEncoder();
const digest = async token => hex(await crypto.subtle.digest("SHA-256", utf8.encode(token)));
const number = n => Number.isSafeInteger(n) && n >= 0;
const text = v => typeof v === "string" && v.length <= 300 && !/[:][/][/]|[\x00-\x1f\\]/.test(v);
const id = v => typeof v === "string" && /^[A-Za-z0-9_-]{11}$/.test(v);
const track = v => id(v?.id) && text(v.title) && text(v.artist) &&
  number(v.ms) && v.ms <= 86400000 && Object.keys(v).length === 4;

export function valid({key, base, value}) {
  if (!number(base) || typeof key !== "string" ||
      !/^(like|list|album|artist|history|stats|hidden|settings):[\w-]{1,128}$/.test(key) ||
      value === undefined || utf8.encode(JSON.stringify(value)).length > 16384) return false;
  if (value === null) return true;
  const [kind, name] = key.split(":");
  switch (kind) {
    case "hidden": return id(name) && value === true;
    case "like": case "history": return track(value) && value.id === name;
    case "list": return text(value.name) && Array.isArray(value.items) &&
      value.items.every(track) && Object.keys(value).length === 2;
    case "stats": return id(name) && Array.isArray(value) && value.length === 4 && value.every(number);
    case "album": case "artist": return text(value.title) && text(value.artist) && Object.keys(value).length === 2;
    case "settings": return (["autoplay","shuffle","personalise"].includes(name) && typeof value === "boolean") ||
      (["language","region"].includes(name) && text(value)) ||
      (name === "volume" && Number.isFinite(value) && value >= 0 && value <= 1);
    default: return false;
  }
}

async function login(env, data) {
  const code = data.code;
  if (code !== undefined && (typeof code !== "string" || !/^[\w-]{20,256}$/.test(code))) return bad();
  const headers = {Accept:"application/json", "User-Agent":"Sondle"};
  const response = await fetch("https://github.com/login/" + (code ? "oauth/access_token" : "device/code"), {
    method:"POST", redirect:"manual", headers,
    body:new URLSearchParams({client_id:env.CLIENT_ID, ...(code ? {
      device_code:code, grant_type:"urn:ietf:params:oauth:grant-type:device_code"
    } : {})}),
  });
  if (!response.ok) return json({error:"Provider unavailable"}, 503);
  const result = await response.json();
  if (!code && result.device_code) return json({code:result.device_code, display:result.user_code,
    interval:result.interval, expires:result.expires_in});
  if (!result.access_token || !code) return json({error:result.error || "denied"}, 401);
  const profile = await fetch("https://api.github.com/user", {
    headers:{...headers, Authorization:"Bearer " + result.access_token}, redirect:"manual"
  });
  if (!profile.ok) return json({error:"Sign in again"},401);
  const {id, login} = await profile.json();
  if (!number(id)) return bad();
  const owner = String(id);
  const token = hex(crypto.getRandomValues(new Uint8Array(32)));
  const hash = await digest(token);
  const db = env.DB;
  const now = Math.floor(Date.now()/1000);
  const results = await db.batch([
    db.prepare("INSERT INTO accounts(owner,generation) VALUES(?,?) ON CONFLICT(owner) DO NOTHING")
      .bind(owner,crypto.randomUUID()),
    db.prepare("DELETE FROM sessions WHERE hash IN (SELECT hash FROM sessions WHERE account=(SELECT generation FROM accounts WHERE owner=?) ORDER BY expires DESC LIMIT -1 OFFSET 7)").bind(owner),
    db.prepare("INSERT INTO sessions SELECT ?, generation, ? FROM accounts WHERE owner=? RETURNING account")
      .bind(hash,now+2592000,owner),
  ]);
  return json({token,login,account:results[2].results[0].account});
}

async function handle(request, env) {
  const path = new URL(request.url).pathname;
  if (request.method !== "POST" || request.headers.has("Origin") ||
      request.headers.get("Content-Type") !== "application/json") return bad();
  const size = Number(request.headers.get("Content-Length"));
  if (!number(size) || size < 2 || size > 65536) return bad();
  const key = request.headers.get("CF-Connecting-IP") || "local";
  if (!(await (path === "/v1/login" ? env.LOGIN : env.LIMIT).limit({key})).success)
    return json({error:"Wait one minute"},429);
  const data = await request.json().catch(() => null);
  if (!data || typeof data !== "object") return bad();
  if (path === "/v1/login") return login(env,data);
  const token = request.headers.get("Authorization")?.match(/^Bearer ([\da-f]{64})$/)?.[1];
  const db = env.DB;
  const hash = token && await digest(token);
  const session = hash && await db.prepare("SELECT account FROM sessions WHERE hash=? AND expires>unixepoch()").bind(hash).first();
  if (!session) return json({error:"Sign in again"},401);
  const account = session.account;
  if (path === "/v1/logout" || path === "/v1/delete") {
    if (path === "/v1/delete" && data.confirm !== account) return bad();
    await (path === "/v1/delete" ?
      db.prepare("DELETE FROM accounts WHERE generation=?").bind(account) :
      db.prepare("DELETE FROM sessions WHERE hash=?").bind(hash)).run();
    return json({ok:true});
  }
  if (path !== "/v1/sync") return bad();
  const {cursor, changes} = data;
  if (!number(cursor) || !Array.isArray(changes) || changes.length > 16 ||
      changes.some(c => !c || !valid(c)) || new Set(changes.map(c=>c.key)).size !== changes.length) return bad();
  // Single D1 transaction. Revisions are monotonically increasing even after deletes.
  const batch = changes.map(({key,base,value}) => base === 0 ?
    db.prepare("INSERT INTO library(account,key,value) VALUES(?,?,?) ON CONFLICT(account,key) DO NOTHING RETURNING seq")
      .bind(account,key,JSON.stringify(value)) :
    db.prepare("UPDATE library SET seq=(SELECT max(seq)+1 FROM library), value=? WHERE account=? AND key=? AND seq=? RETURNING seq")
      .bind(JSON.stringify(value),account,key,base));
  batch.push(db.prepare("SELECT seq,key,value FROM library WHERE account=? AND seq>? ORDER BY seq LIMIT 17").bind(account,cursor));
  const results = await db.batch(batch);
  const rows = results.pop().results;
  const page = rows.slice(0,16).map(r=>({...r,value:JSON.parse(r.value)}));
  // Preserve the floating-point representation hashed by Preview 6 at both volume endpoints.
  for (const row of page) {
    if (row.key === "settings:volume" && (row.value === 0 || row.value === 1)) {
      if ("rawJSON" in JSON && typeof JSON.rawJSON === "function") row.value = JSON.rawJSON(row.value.toFixed(1));
    }
  }
  return json({page,more:rows.length>16,cursor:page.at(-1)?.seq ?? cursor,
    accepted:results.map(r=>r.results[0]?.seq ?? null)});
}

export default {async fetch(request,env) {
  try {return await handle(request,env);}
  catch (e) {
    return String(e).includes("CHECK constraint") ? json({error:"Storage limit"},413) :
      json({error:"Temporarily unavailable"},503);
  }
}};
