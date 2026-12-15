import {DatabaseSync} from "node:sqlite";
import {readFileSync} from "node:fs";
import assert from "node:assert/strict";
import test from "node:test";
import worker from "./worker.mjs";

const sql = new DatabaseSync(":memory:");
sql.exec(readFileSync(new URL("migrations/0001.sql",import.meta.url),"utf8"));
const DB = {
  prepare(query) {
    return {bind(...params) {
      const stmt = sql.prepare(query);
      return {run:()=>stmt.run(...params), first:()=>stmt.get(...params), all:()=>stmt.all(...params)};
    }};
  },
  batch(list) {
    sql.exec("BEGIN");
    try {
      const result = list.map(s=>({results:s.all()}));
      sql.exec("COMMIT");
      return result;
    } catch (e) {sql.exec("ROLLBACK"); throw e;}
  }
};
const limit = {limit:()=>({success:true})};
let user = 1;
globalThis.fetch = async url => Response.json(url.endsWith("/user") ? {id:user,login:"test"} : {access_token:"test"});
async function call(route,data,token,status=200,raw=false) {
  const body = JSON.stringify(data);
  const res = await worker.fetch(new Request("https://example.org/v1/"+route,{
    method:"POST",body,headers:{"Content-Type":"application/json",
      "Content-Length":Buffer.byteLength(body),Authorization:"Bearer "+token}
  }),{DB,LOGIN:limit,LIMIT:limit,CLIENT_ID:"test"});
  assert.equal(res.status,status);
  return raw ? res.text() : res.json();
}
const login = ()=>call("login",{code:"z".repeat(40)});
test("isolation, stale writes, retries, tombstones, sessions and deletion",async()=>{
  const a = await login(), b = await login();
  user++;
  const c = await login();
  const change = {key:"settings:volume",value:0.5,base:0};
  const sync = (token,changes=[],cursor=0,status)=>call("sync",{cursor,changes},token,status);
  await sync("bad",[],0,401);
  await sync(a.token,[{...change,key:"list:1",value:{name:"x",items:[{url:"https://host"}]}}],0,400);
  const first = await sync(a.token,[change]);
  assert.equal(first.accepted[0],first.cursor);
  assert.equal((await sync(c.token)).page.length,0);
  assert.deepEqual((await sync(a.token,[change])).accepted,[null]);
  const deleted = await sync(b.token,[{...change,base:first.cursor,value:null}],first.cursor);
  assert.ok(deleted.cursor>first.cursor);
  assert.equal(deleted.page[0].value,null);
  assert.deepEqual((await sync(a.token,[{...change,base:first.cursor}])).accepted,[null]);
  assert.equal((await sync(a.token,[],deleted.cursor)).page.length,0);
  await call("logout",{},a.token);
  await sync(a.token,[],0,401);
  await call("delete",{confirm:c.account},b.token,400);
  await call("delete",{confirm:a.account},b.token);
  await sync(b.token,[],0,401);
  assert.equal(sql.prepare("SELECT count(*) n FROM library").get().n,0);
  await sync(c.token);
});
test("pagination, duplicate keys, SQL metacharacters, expiry",async()=>{
  const {token}=await login();
  const changes=Array.from({length:16},(_,i)=>({base:0,key:"album:"+i,value:{title:"O'Neil",artist:"Name"}}));
  await call("sync",{cursor:0,changes:[changes[0],changes[0]]},token,400);
  await call("sync",{cursor:0,changes},token);
  const r=await call("sync",{cursor:0,changes:[{...changes[0],key:"artist:b"}]},token);
  assert.ok(r.more);
  assert.equal((await call("sync",{cursor:r.cursor,changes:[]},token)).page.length,1);
  sql.exec("UPDATE sessions SET expires=0");
  await call("sync",{cursor:0,changes:[]},token,401);
});

test("device and profile redirects fail closed in Workers",async()=>{
  const saved=globalThis.fetch;
  try {
    for (const profile of [false,true]) {
      const seen=[];
      globalThis.fetch=async(url,opts)=>{
        seen.push(url);
        assert.equal(opts.redirect,"manual");
        if (profile && url.endsWith("access_token")) return Response.json({access_token:"synthetic"});
        return new Response(null,{status:302,headers:{Location:"https://example.invalid/redirect"}});
      };
      await call("login",profile?{code:"x".repeat(40)}:{},undefined,profile?401:503);
      assert.equal(seen.length,profile?2:1);
      assert.ok(seen.every(url=>["github.com","api.github.com"].includes(new URL(url).hostname)));
    }
  } finally {
    globalThis.fetch=saved;
  }
});

test("volume endpoints round-trip as desktop floats and settle on the next sync",async()=>{
  user++;
  const {token}=await login();
  let cursor=0;
  for (const value of [1,0,0.375,null]) {
    const changes=[{key:"settings:volume",base:cursor,value}];
    const wire=await call("sync",{cursor,changes},token,200,true);
    const result=JSON.parse(wire);
    assert.equal(result.page[0].value,value);
    if (value===0 || value===1) assert.ok(wire.includes('"value":'+value+'.0}'));
    cursor=result.cursor;
    assert.deepEqual(await call("sync",{cursor,changes:[]},token),
      {page:[],more:false,cursor,accepted:[]});
  }
});
