import csv,math,pathlib,sys
p=pathlib.Path(__file__).parent
for n in [4,1]:
 rows=list(csv.reader(open(p/f'{n}.csv')))
 header=rows.pop(0)
 data=[list(map(int,r)) for r in rows]
 assert len(data)==450*n
 log=(p/f'{n}.txt').read_text()
 for i,row in enumerate(data):
  assert row[:3]==[i//450,i//50%9,i%50]
  assert sum(row[3:8])==row[8]
  assert row[3:5]==data[i//50*50][3:5]
  if i%50: assert row[5]>=sum(data[i-1][5:8])
 for j in range(3,9):
  a=sorted(r[j] for r in data)
  b=[a[math.ceil(len(a)*k/100)-1] for k in (50,95,99,100)]
  assert f'{header[j]} p50={b[0]} p95={b[1]} p99={b[2]} max={b[3]}' in log
 print(n,len(data),'verified, max row',max(data,key=lambda r:r[8]),'p99 row',sorted(data,key=lambda r:r[8])[math.ceil(.99*len(data))-1])
