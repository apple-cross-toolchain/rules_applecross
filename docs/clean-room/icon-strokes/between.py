"""between.py OUT: eight pictures of noise in RGB, each with a row exactly between two whose distances are the same and whose rounded
weights leave 2 of 16,384. The eight are picked by seed out of 172 pairs of heights with such a row, for widths from 1,030 to 2,046 (so that nothing is
halved). All are closed: they only ask whether each of the two takes half. Added to OUT/list.txt for thumb-files.swift."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from pictures import png,wanted
SIZES=((1712,155),(1628,336),(1372,216),(1610,596),(1300,672),(1630,604),(1615,346),(1855,234))
if __name__=='__main__':
    o=sys.argv[1]; R=random.Random(80502); os.makedirs(f'{o}/second/png',exist_ok=True)
    with open(f'{o}/list.txt','a') as L:
        for w,h in SIZES: open(f'{o}/second/png/B{w}x{h}.png','wb').write(png(w,h,2,R)); L.write(f'second B{w}x{h} {wanted(w,h)}\n')
