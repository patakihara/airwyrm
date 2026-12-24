import { readdirSync } from 'node:fs';
const R=process.cwd()+'/src/';
const { openDatabase } = await import(R+'store/connection.ts'); const { listUsers } = await import(R+'store/users.ts');
const { seedsOf } = await import(R+'store/browse.ts'); const { runBrowse } = await import(R+'browse/job.ts');
const db=openDatabase(readdirSync('/tmp').filter(d=>d.startsWith('auralis-recorded-')).map(d=>`/tmp/${d}/data/auralis.sqlite`).pop()!);
const u=listUsers(db)[0]!; const show=(w:string)=>console.log(w, JSON.stringify(seedsOf(db,u.id,'music')));
show('before'); await runBrowse({db,sources:{},clients:()=>({abs:null,jellyfin:null}) as never,now:Date.now,sleep:async()=>{},log:console as never}); show('after');
