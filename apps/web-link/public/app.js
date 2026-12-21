import { loadCrypto } from "./sharely-link-core.js";

const $ = (id) => document.getElementById(id);
const hex = (b) => [...b].map(x => x.toString(16).padStart(2,"0")).join("");
const unhex = (s) => { if (!/^(?:[0-9a-f]{2})+$/i.test(s)) throw Error("Invalid hex"); return Uint8Array.from(s.match(/../g), x => parseInt(x,16)); };
let wasm;
async function getWasm() { if (!wasm) wasm = await loadCrypto(await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer()); return wasm; }
function takeOutput(n) { const p=wasm.w.output_ptr(); return new Uint8Array(wasm.w.memory.buffer,p,n).slice(); }
function put(bytes) { const p=wasm.w.alloc(bytes.length); new Uint8Array(wasm.w.memory.buffer,p,bytes.length).set(bytes); return [p,bytes.length]; }
async function seedCreate() { await getWasm(); wasm.w.generate_seed(); const seed=takeOutput(64); $("seed").value=hex(seed); await saveSeed(seed); }
async function saveSeed(seed) {
  // A non-extractable AES key wraps the device seed; the wrapped seed is persisted in IndexedDB.
  const db = await new Promise((resolve,reject)=>{const q=indexedDB.open("sharely-web",1);q.onupgradeneeded=()=>q.result.createObjectStore("keys");q.onsuccess=()=>resolve(q.result);q.onerror=()=>reject(q.error);});
  let wrapping=await new Promise((resolve,reject)=>{const tx=db.transaction("keys","readonly"),q=tx.objectStore("keys").get("wrapping");q.onsuccess=()=>resolve(q.result);q.onerror=()=>reject(q.error);});
  if(!wrapping){wrapping=await crypto.subtle.generateKey({name:"AES-GCM",length:256},false,["encrypt","decrypt"]);await new Promise((resolve,reject)=>{const tx=db.transaction("keys","readwrite");tx.objectStore("keys").put(wrapping,"wrapping");tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error);});}
  const iv=crypto.getRandomValues(new Uint8Array(12)), sealed=new Uint8Array(await crypto.subtle.encrypt({name:"AES-GCM",iv},wrapping,seed));
  await new Promise((resolve,reject)=>{const tx=db.transaction("keys","readwrite");tx.objectStore("keys").put({iv:[...iv],sealed:[...sealed]},"device");tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error);});
}
async function api(path, method="GET", body, token) { const r=await fetch($("server").value.replace(/\/$/,"")+path,{method,headers:{...(body?{"content-type":"application/json"}:{}),...(token?{authorization:`Bearer ${token}`}:{})},body:body?JSON.stringify(body):undefined,cache:"no-store"}); if(!r.ok) throw Error((await r.text())||`HTTP ${r.status}`); return r.status===204?null:r.json(); }
async function signIn() {
 const seed=unhex($("seed").value.trim()); if(seed.length!==64) throw Error("Seed must be 64 bytes."); await getWasm();
 const [sp,sl]=put(seed); try { const idn=wasm.w.device_id(sp,sl); if(idn<0) throw Error("Invalid seed"); const id=takeOutput(idn), device=hex(id);
 const ch=await api("/v1/auth/challenge","POST",{device_id:device}); const [np,nl]=put(unhex(ch.nonce)),[dp,dl]=put(id); let sig; try { const n=wasm.w.sign_auth(sp,sl,np,nl,dp,dl); if(n<0) throw Error("Could not sign challenge"); sig=hex(takeOutput(n)); } finally { wasm.w.dealloc(np,nl);wasm.w.dealloc(dp,dl); }
 const session=await api("/v1/auth/token","POST",{device_id:device,nonce:ch.nonce,signature:sig}); await saveSeed(seed); await dashboard(session.token,session.user_id,device);
 } finally { wasm.w.dealloc(sp,sl); }
}
async function dashboard(token,user,device) {
 $("dashboard").hidden=false; $("account").textContent=`User ${user} · device ${device}`;
 const [usage,inbox,links]=await Promise.all([api("/v1/usage","GET",null,token),api("/v1/mailbox/inbox","GET",null,token),api("/v1/links","GET",null,token)]);
 $("usage").textContent=JSON.stringify(usage,null,2); $("inbox").replaceChildren(...inbox.map(x=>{const li=document.createElement("li");li.textContent=`${x.share_id} · ${x.size_bytes} bytes · ${x.chunk_count} chunks`;return li;})); renderLinks(links,token);
 $("upload").onclick=()=>upload(token).catch(fail);
}
function renderLinks(links,token){const ul=$("links");ul.replaceChildren(...links.map(x=>{const li=document.createElement("li"),label=document.createElement("span");label.textContent=`${x.link_id} · ${x.size_bytes} bytes · ${x.completed?"ready":"pending"} `;const b=document.createElement("button");b.textContent="Revoke";b.onclick=async()=>{await api(`/v1/links/${x.link_id}`,"DELETE",null,token);li.remove();};li.append(label,b);return li;}));}
async function upload(token){
 const file=$("file").files[0];if(!file)throw Error("Choose a file first.");const chunkSize=1024*1024,count=Math.ceil(file.size/chunkSize);if(!count)throw Error("Empty files are not supported yet.");
 const rec=await api("/v1/links","POST",{size_bytes:file.size,chunk_size:chunkSize,chunk_count:count,cipher:1},token);const key=crypto.getRandomValues(new Uint8Array(32)),id=unhex(rec.link_id);await getWasm();let uploaded=0;
 for(let i=0;i<count;i++){const plain=new Uint8Array(await file.slice(i*chunkSize,Math.min(file.size,(i+1)*chunkSize)).arrayBuffer()),[kp,kl]=put(key),[ip,il]=put(id),[bp,bl]=put(plain);try{const n=wasm.w.encrypt_chunk(1,kp,kl,ip,il,i,i+1===count?1:0,bp,bl);if(n<0)throw Error("Encryption failed");const cipher=takeOutput(n);const r=await fetch(`${$("server").value.replace(/\/$/,"")}/v1/links/${rec.link_id}/chunks/${i}`,{method:"PUT",headers:{authorization:`Bearer ${token}`,"content-type":"application/octet-stream"},body:cipher});if(!r.ok)throw Error(`Upload failed (${r.status})`);uploaded+=cipher.length;}finally{wasm.w.dealloc(kp,kl);wasm.w.dealloc(ip,il);wasm.w.dealloc(bp,bl);}}
 await api(`/v1/links/${rec.link_id}/complete`,"POST",{},token);const b64=(b)=>btoa(String.fromCharCode(...b)).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/g,"");const url=`${location.origin}/l/${rec.link_id}#k=${b64(key)}&n=${b64(new TextEncoder().encode(file.name))}`;const p=document.createElement("p");p.textContent=`Encrypted link ready: ${url}`;$("status").after(p);await navigator.clipboard?.writeText(url);$("status").textContent=`Uploaded ${uploaded} encrypted bytes.`;
}
function fail(e){$("status").textContent=e?.message||"Request failed";}
$("create").onclick=()=>seedCreate().catch(fail);$("signin").onclick=()=>signIn().catch(fail);
if(!$("server").value) $("server").value=location.origin;
