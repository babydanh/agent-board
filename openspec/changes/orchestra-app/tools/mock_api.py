
import base64,json,re,sys,threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
seen=open(sys.argv[2],'w',encoding='utf8');n=[0]
def T(t):return {'type':'text','text':t}
def U(name,inp):
    n[0]+=1;return {'type':'tool_use','id':'toolu_%04d'%n[0],'name':name,'input':inp}
def text_of(m):
    c=m['content'];return c if isinstance(c,str) else '\n'.join(x.get('text','') for x in c if x.get('type')=='text')
def scripted(ms):
    # The newest user text holding SCRIPT:<base64 of [[["Tool",{input}] or "text", ...], ...]>: one inner list per model call.
    for i in range(len(ms)-1,-1,-1):
        hit=re.search(r'SCRIPT:([A-Za-z0-9+/=]+)',text_of(ms[i])) if ms[i]['role']=='user' else None
        if not hit:continue
        steps=json.loads(base64.b64decode(hit[1]));step=sum(1 for m in ms[i:] if m['role']=='assistant')
        return [T(x) if isinstance(x,str) else U(x[0],x[1]) for x in steps[step]] if step<len(steps) else [T('Done.')]
def plan(b):
    ms=b['messages']
    if b.get('tools') and (s:=scripted(ms)):return s
    first=json.dumps([m for m in ms if m['role']=='user'][0]['content']);
    step=sum(1 for m in ms if m['role']=='assistant')
    if not b.get('tools'):return [T('title')]
    names=[t.get('name') for t in b['tools']]
    if 'SUBX' in first:
        return [U('Read',{'file_path':'a.txt'})] if step==0 else [T('sub answer ok')]
    if 'MAINGO' not in first:return [T('ok')]
    AG='Agent' if 'Agent' in names else 'Task'
    s=[[T('Planning.'),U('TaskCreate',{'subject':'Read a','description':'d','activeForm':'Reading a'}),U('TaskCreate',{'subject':'Compare','description':'d2'})],
       [U('TaskUpdate',{'taskId':'2','addBlockedBy':['1']}),U('TaskUpdate',{'taskId':'1','status':'in_progress'})],
       [U(AG,{'description':'Read a','prompt':'SUBX one','subagent_type':'general-purpose'}),U(AG,{'description':'Read b','prompt':'SUBX two','subagent_type':'general-purpose'})],
       [U('AskUserQuestion',{'questions':[{'question':'Which wins?','header':'Win','multiSelect':False,'options':[{'label':'A','description':'a'},{'label':'B','description':'b'}]}]})],
       [U('Bash',{'command':'echo done > c.txt','description':'write c'})],
       [T('Finished.')]]
    return s[step] if step<len(s) else [T('Finished again.')]
class H(BaseHTTPRequestHandler):
    def log_message(self,*a):pass
    def do_GET(self):self.send_response(404);self.end_headers()
    def do_HEAD(self):self.do_GET()
    def do_POST(self):
        b=json.loads(self.rfile.read(int(self.headers.get('content-length',0))) or b'{}')
        if 'count_tokens' in self.path:
            o=b'{"input_tokens":10}';self.send_response(200);self.send_header('content-type','application/json');self.end_headers();self.wfile.write(o);return
        if '/v1/messages' not in self.path:self.send_response(404);self.end_headers();return
        seen.write(json.dumps({'names':[t.get('name') for t in b.get('tools') or []],'agent':[t for t in b.get('tools') or [] if t.get('name') in('Agent','Task','TaskCreate','TaskUpdate')] if len(b['messages'])<2 else 0})+'\n');seen.flush()
        c=plan(b);st='tool_use' if any(x['type']=='tool_use' for x in c) else 'end_turn'
        ev=[('message_start',{'message':{'id':'msg_%d'%id(b),'type':'message','role':'assistant','model':b['model'],'content':[],'stop_reason':None,'stop_sequence':None,'usage':{'input_tokens':10,'output_tokens':1}}})]
        for i,x in enumerate(c):
            if x['type']=='text':ev+= [('content_block_start',{'index':i,'content_block':{'type':'text','text':''}}),('content_block_delta',{'index':i,'delta':{'type':'text_delta','text':x['text']}})]
            else:ev+= [('content_block_start',{'index':i,'content_block':{**x,'input':{}}}),('content_block_delta',{'index':i,'delta':{'type':'input_json_delta','partial_json':json.dumps(x['input'])}})]
            ev.append(('content_block_stop',{'index':i}))
        ev+=[('message_delta',{'delta':{'stop_reason':st,'stop_sequence':None},'usage':{'output_tokens':5}}),('message_stop',{})]
        self.send_response(200);self.send_header('content-type','text/event-stream');self.end_headers()
        for k,v in ev:self.wfile.write(('event: %s\ndata: %s\n\n'%(k,json.dumps({'type':k,**v}))).encode());self.wfile.flush()
s=ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H);threading.Timer(400,s.shutdown).start();s.serve_forever()
