import sqlite3,glob
f=sorted(glob.glob('/tmp/auralis-recorded-*/data/auralis.sqlite'))[-1]
d=sqlite3.connect(f,timeout=20)
for r in d.execute("select track_id,title,played_ms/1000.0,skipped,planned,time(at/1000,'unixepoch') from imported_plays where source='airwyrm' order by at"): print('  ',*r)
print('   session history:',d.execute("select count(*) from play_history where queue='music'").fetchone()[0])
