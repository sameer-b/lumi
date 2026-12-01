"""Plot measured CA-to-D0 timing from analysis JSON; optional matplotlib needed."""
import argparse
import json
from pathlib import Path


def main():
    import matplotlib
    matplotlib.use('Agg')
    import matplotlib.pyplot as plt
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('analysis',type=Path);parser.add_argument('output',type=Path)
    args=parser.parse_args();report=json.loads(args.analysis.read_text())
    if not report['trace_complete_without_drops']:raise ValueError('A complete drop-free trace is required.')
    cycles=report['cycles'];known=next(row for row in cycles if row['ack_times_s']);missing=next(row for row in cycles if not row['ack_times_s'])
    fig,ax=plt.subplots(figsize=(9.5,4.3))
    fig.subplots_adjust(left=.19,right=.98,top=.86,bottom=.29)
    for y,(name,row) in enumerate([('ACK received',known),('No ACK observed',missing)]):
        base=row['start_time_s'];first=row['first_color_data_time_s']-base;last=row['last_color_completion_time_s']-base;mask=row['mask_time_s']-base
        ax.barh(y,first,left=0,height=.32,color='#C4CCD6',label='Before color data' if y==0 else None)
        ax.barh(y,last-first,left=first,height=.32,color='#4679C8',label='Color bulk OUT' if y==0 else None)
        ax.barh(y,mask-last,left=last,height=.32,color='#D9A441' if y==0 else '#D06666',label='Reply/quiet window' if y==0 else None)
        if row['ack_times_s']:
            ack=row['ack_times_s'][0]-base;ax.scatter([ack],[y],marker='v',s=85,color='#146B46',zorder=5,label='ACK prefix observed')
            ax.annotate(f'ACK at {ack:.3f}s',(ack,y),xytext=(ack-.7,y-.36),fontsize=9)
        else:ax.annotate('No positive bulk-IN completion',(last+.1,y),xytext=(2.5,y+.42),fontsize=9)
        ax.scatter([mask],[y],marker='|',s=250,color='#202020',zorder=6)
        ax.text(mask+.06,y,f'Mask command\n{mask:.3f}s',va='center',fontsize=9)
    ax.set_yticks([0,1],['ACK received','No ACK observed']);ax.invert_yaxis()
    ax.set_xlim(0,5.5);ax.set_ylim(1.7,-.65);ax.set_xlabel('Seconds after color command (host-controller timestamps)')
    ax.set_title('Measured LCD color phase; mask transfer and settle follow')
    ax.grid(axis='x',alpha=.2);ax.set_axisbelow(True)
    handles,labels=ax.get_legend_handles_labels()
    fig.legend(handles,labels,loc='lower center',bbox_to_anchor=(.55,.01),ncol=2,frameon=False,fontsize=9)
    fig.savefig(args.output,dpi=170)


if __name__=='__main__':main()
