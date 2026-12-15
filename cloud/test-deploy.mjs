import assert from "node:assert/strict";
import test from "node:test";
import {deploy} from "./deploy.mjs";
const env={CLOUDFLARE_ACCOUNT_ID:"a".repeat(32),CLOUDFLARE_API_TOKEN:"fixture",
 SONDLE_GITHUB_CLIENT_ID:"fixtureclient123",SONDLE_FREE:"confirmed"};
const uuid="12345678-1111-2222-3333-123456789abc";
const template='name = "sondle-sync"\ndatabase_id = "REPLACE_WITH_D1_ID"';
const db=JSON.stringify([{name:"sondle",uuid}]);
test("refuse unconfirmed plan, missing token and unrecognised database",()=>{
 for(const bad of [{SONDLE_FREE:""},{CLOUDFLARE_API_TOKEN:""},{SONDLE_GITHUB_CLIENT_ID:"a\nb"},{}]){
   const calls=[];
   assert.throws(()=>deploy({...env,...bad},a=>{calls.push(a[1]);return db},template,assert.fail));
   assert.ok(calls.every(a=>a==="list"));
 }
});
test("first deploy and a reviewed migration",()=>{
 for(const existing of [false,true]){
   let created=existing;
   const calls=[];
   deploy({...env,SONDLE_D1_ID:existing?uuid:""},a=>{
     calls.push(a.join(" "));
     if(a[1]==="create"){assert.deepEqual(a,["d1","create","sondle"]);created=true;}
     return created?db:"[]";
   },template,t=>assert.ok(t.includes(uuid) && !t.includes("fixture")));
   assert.equal(calls.some(c=>c.includes("create")),!existing);
   assert.ok(calls.at(-3).includes("--dry-run"));
   assert.ok(calls.at(-2).includes("--remote"));
   assert.ok(calls.at(-1).startsWith("deploy --config"));
 }
});
