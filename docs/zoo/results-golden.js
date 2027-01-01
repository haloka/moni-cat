// 按 docs/zoo-protocol.md 的“一局的结果怎么算”写的第三份实现，只用来生成标准答案。
const rnd=(s)=>()=>{s=(s+0x6d2b79f5)|0;let t=Math.imul(s^(s>>>15),1|s);t=(t+Math.imul(t^(t>>>7),61|t))^t;return((t^(t>>>14))>>>0)/4294967296;};
function results(slips,crown){const P=slips.map(s=>s.no),has=new Set(P),z={};for(const n of P)z[n]={no:n,ko:0,out:0,assist:0,ram:0,shot:0,taken:0,best:0,crown:0,paid:0};const all=[];
 for(const s of slips){s.kos.forEach((k,i)=>{z[s.no].out++;if(has.has(k.by)){z[s.no].paid++;z[k.by].ko++;if(s.no===crown)z[k.by].crown++;}for(const h of new Set(k.help))if(has.has(h)&&h!==k.by&&h!==s.no)z[h].assist++;all.push([k.at,s.no,i,k.by]);});
  for(const h of s.hurt)if(has.has(h.by)){z[h.by].ram+=h.ram;z[h.by].shot+=h.shot;z[s.no].taken+=h.ram+h.shot;}}
 all.sort((a,b)=>a[0]-b[0]||a[1]-b[1]||a[2]-b[2]);const st={};for(const [,v,,by] of all){if(has.has(by)){st[by]=(st[by]||0)+1;z[by].best=Math.max(z[by].best,st[by]);}st[v]=0;}
 const r=Object.values(z).sort((a,b)=>b.ko-a.ko||a.out-b.out||(b.ram+b.shot)-(a.ram+a.shot)||a.no-b.no);
 return r.map((x,i)=>({no:x.no,place:i+1,ko:x.ko,out:x.out,assist:x.assist,ram:x.ram,shot:x.shot,taken:x.taken,best:x.best,xp:P.length<2?0:15+20*x.ko+8*x.assist+5*x.paid+15*x.crown+(i===0&&x.ko>0?20:0)}));}
const cases=[];const add=(name,slips,crown)=>cases.push({name,crown,slips,want:results(slips,crown)});
add('一个人不算',[{no:1,kos:[],hurt:[]}],0);
add('没人倒下，比伤害再比编号',[{no:3,kos:[],hurt:[{by:1,ram:0,shot:9}]},{no:1,kos:[],hurt:[]},{no:2,kos:[],hurt:[{by:3,ram:5,shot:4}]}],0);
add('没交单子的人不算，重复的助攻只算一次',[{no:1,kos:[{by:9,with:'ram',at:3,help:[2,2,9,1]}],hurt:[{by:9,ram:80,shot:0},{by:2,ram:0,shot:20}]},{no:2,kos:[{by:1,with:'shot',at:3,help:[9,1]}],hurt:[{by:1,ram:10,shot:90}]}],2);
add('同一秒倒下，按编号和次序接连胜',[{no:1,kos:[{by:2,with:'ram',at:10,help:[]},{by:2,with:'ram',at:10,help:[]}],hurt:[]},{no:2,kos:[{by:1,with:'ram',at:10,help:[]}],hurt:[]}],1);
for(let c=0;c<6;c++){const r=rnd(100+c),n=2+Math.floor(r()*9),ids=[...Array(n)].map((_,i)=>i+1+(c%2?i:0));const sl=ids.map(no=>{const o=ids.filter(x=>x!==no),pick=()=>o[Math.floor(r()*o.length)];const kos=[...Array(Math.floor(r()*9))].map(()=>({by:pick(),with:r()<.5?'ram':'shot',at:Math.round(r()*1800)/10,help:[...Array(Math.floor(r()*3))].map(pick)})).sort((a,b)=>a.at-b.at);return {no,kos,hurt:o.filter(()=>r()<.8).map(by=>({by,ram:Math.floor(r()*200),shot:Math.floor(r()*300)}))};});add('随机 '+(c+1),sl.sort(()=>r()-.5),ids[c%n]);}
const next=(l)=>60+40*l;const level=(xp)=>{let lv=1;while(lv<30&&xp>=next(lv)){xp-=next(lv);lv++;}return lv===30?{lv,xp:0,need:0}:{lv,xp,need:next(lv)};};
console.log(JSON.stringify({cases,levels:[0,99,100,239,240,2339,2340,19139,19140,999999].map(xp=>({total:xp,want:level(xp)}))},null,1));
