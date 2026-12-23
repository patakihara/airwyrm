import { readFileSync, readdirSync } from 'node:fs';
const R=process.cwd()+'/src/';
const { openDatabase } = await import(R+'store/connection.ts'); const { listUsers } = await import(R+'store/users.ts');
const { replaceSeeds, writeCandidates } = await import(R+'store/browse.ts');
const { replayFetch } = await import(R+'adapters/http/replay.ts'); const { recordingSchema } = await import(R+'adapters/http/recording.ts');
const { AudibleClient } = await import(R+'adapters/audible/client.ts'); const { ItunesClient } = await import(R+'adapters/itunes/client.ts');
const { YtMusicClient } = await import(R+'adapters/ytmusic/client.ts'); const { SongCatalogue } = await import(R+'music/catalogue.ts');
const rec=(u:string,c:string)=>recordingSchema.parse(JSON.parse(readFileSync(`${R}adapters/${u}/recordings/${c}.json`,'utf8')));
const baseUrl='http://upstream.invalid';
const dir=readdirSync('/tmp').filter(d=>d.startsWith('auralis-recorded-')).map(d=>`/tmp/${d}/data/auralis.sqlite`).pop()!;
const db=openDatabase(process.argv[2]??dir); const log={info(){},warn(){},error(){}} as never;
const cat=new SongCatalogue({client:new YtMusicClient({baseUrl,fetch:replayFetch([rec('ytmusic','next-radio')]),now:Date.now}),db,now:Date.now,log});
const songs=(await cat.radio('lYBUbBu4W08')).map((r:any)=>({source:'ytmusic',id:r.id,item:null}));
const books=(await new AudibleClient({baseUrl,fetch:replayFetch([rec('audible','similar-hail-mary')])}).similar('B08G9PRS1K')).map((p:any)=>({source:'audible',id:p.asin,item:p}));
const shows=(await new ItunesClient({baseUrl,fetch:replayFetch([rec('itunes','lookup')])}).lookup(['1651876897','1380008439'])).map((s:any)=>({source:'applepodcasts',id:s.itunesId,item:s}));
const half=(l:any[],n:number)=>l.filter((_,i)=>i%2===n);
for(const [m,l] of [['music',songs],['books',books],['podcasts',shows]] as const){
 const seeds=[0,1].map(n=>({seed:`x:${m}${n}`,title:({music:['Femininomenon','Rumours'],books:['Powers','Exhalation'],podcasts:['Megacorp','Marshall Islands']} as any)[m][n],heard:!(m==='music'&&n===1)}));
 for(const u of listUsers(db)) replaceSeeds(db,u.id,m,seeds);
 seeds.forEach((s,n)=>writeCandidates(db,m,s.seed,half(l,n),Date.now()));
 console.log(m,l.length);
}
db.close();
