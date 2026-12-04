"""Optional, synthetic browser proof; does not accept a source manuscript."""
import os, pathlib, re, subprocess, sys, tempfile, urllib.request, urllib.error, json, zipfile
import xml.etree.ElementTree as ET
from playwright.sync_api import sync_playwright
bin,chrome,*engine=sys.argv[1:]
engine=engine[0] if engine else 'chromium'
with tempfile.TemporaryDirectory(prefix='local-editor-proof-') as tmp:
    root=pathlib.Path(tmp)
    book=root/'story.md'
    book.write_text('# Chapter One\n\nShirin looked at <footnote> & read quietly.\n\nFarhad closed the book in silence.\n\n# Chapter Two\n\nThis other chapter must remain separate.\n')
    project=root/'book'
    cli=lambda *args: subprocess.check_output([bin,'project',*map(str,args)],text=True)
    cli('create',project,'--name','Synthetic Browser Contract')
    cli('import',project,book)
    cli('analyze',project)
    cli('translate',project,'--provider','echo')
    server=subprocess.Popen([bin,'project','editor-probe',str(project),'1'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env={**os.environ,'NO_PROXY':'127.0.0.1'})
    try:
        assert 'private browser link' in server.stdout.readline()
        url=server.stdout.readline().strip()
        assert re.fullmatch(r'http://127\.0\.0\.1:[0-9]+/#[a-f0-9]{64}',url), 'invalid private URL shape'
        base,token=url.rstrip('/').split('/#')
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def rejected(path, headers, body, expected):
            req=urllib.request.Request(base+path,data=body,headers=headers)
            try:
                opener.open(req,timeout=4)
            except urllib.error.HTTPError as e:
                assert e.code==expected,(e.code,expected)
                assert b'Shirin' not in e.read()
            else:
                raise AssertionError('unapproved request returned success')
        auth={'Origin':base,'Sec-Fetch-Site':'same-origin','Content-Type':'application/json','X-Editor-Capability':token}
        rejected('/chapter',dict(auth,**{'X-Editor-Capability':'0'*64}),b'{}',404)
        rejected('/chapter',dict(auth,Origin='http://elsewhere.invalid:8000'),b'{}',404)
        rejected('/chapter',dict(auth,Host='elsewhere.invalid'),b'{}',404)
        rejected('/chapter',dict(auth,**{'Sec-Fetch-Site':'cross-site'}),b'{}',404)
        rejected('/chapter?x=y',auth,b'{}',404)
        rejected('/save',auth,b'{}',400)
        rejected('/save',auth,b'x'*(2*1024*1024+1),413)
        snapshot=json.load(opener.open(urllib.request.Request(base+'/chapter',data=b'{}',headers=auth),timeout=4))
        rejected('/save',auth,json.dumps({'version':2,'project_id':snapshot['project_id'],'chapter_index':1,'edits':[]}).encode(),409)
        assert snapshot['title_basis']['expected_revision_count']==0
        direct={**snapshot['title_basis'],'project_id':snapshot['project_id'],'chapter_index':0,
                'expected_title':snapshot['title'],'new_title':'عنوان نادرست'}
        rejected('/save-title',auth,json.dumps(dict(direct,chapter_index=1)).encode(),409)
        rejected('/save-title',auth,json.dumps(dict(direct,reviewer='unverified reviewer')).encode(),409)
        rejected('/save-title',auth,json.dumps(dict(direct,new_title='first\nsecond')).encode(),400)

        before='شیرین می‌رود؛ نشانی editor@example.invalid، (۱۲).'
        second='فرهاد می‌رود تا نامه‌ای بنویسد.'
        late='بعدتر، این آخرین تغییر است.'
        conflicting='این نسخهٔ قدیمی نباید ذخیره شود.'
        unaffected='این پیش‌نویس نباید کنار نسخهٔ قدیمی اعمال شود.'
        outgoing=[]
        with sync_playwright() as pw:
            if engine=='chromium':
                browser=pw.chromium.launch(executable_path=chrome,headless=True,chromium_sandbox=True,args=[
                    '--disable-background-networking','--disable-component-update','--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1','--no-proxy-server'])
            elif engine=='firefox':
                browser=pw.firefox.launch(headless=True,firefox_user_prefs={
                    'network.proxy.type':0, 'network.trr.mode':5,
                    'network.captive-portal-service.enabled':False,
                    'network.connectivity-service.enabled':False,
                    'app.update.enabled':False, 'gfx.webrender.force-disabled':True, 'layers.acceleration.disabled':True, 'media.hardware-video-decoding.enabled':False,
                })
            else:
                browser=pw.webkit.launch(headless=True)
            context=browser.new_context(viewport={'width':390,'height':844})
            context.route('**/*',lambda route: route.continue_() if route.request.url.startswith(base+'/') else route.abort())
            context.on('request',lambda r: outgoing.append(r.url))
            tab,stale=context.new_page(),context.new_page()
            for page in [tab,stale]:
                response=page.goto(url)
                assert 'no-store'==response.headers['cache-control']
                assert 'frame-ancestors' in response.headers['content-security-policy']
                page.locator('#draft').wait_for()
                page.wait_for_function('() => !document.querySelector("#draft").disabled')
                assert not page.evaluate('location.hash')
                assert page.locator('#source').inner_text()=='Shirin looked at <footnote> & read quietly.'
                assert page.locator('#source *').count()==0
                assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
            tab.locator('#draft').fill(before)
            tab.locator('#paragraph').select_option(index=1)
            tab.locator('#draft').fill(second)
            tab.locator('#save').click()
            tab.wait_for_function('() => document.querySelector("#status").textContent === "در پروژه ذخیره شد."')
            assert tab.locator('#draft').input_value()==second
            stale.locator('#draft').fill(conflicting)
            stale.locator('#paragraph').select_option(index=1)
            stale.locator('#draft').fill(unaffected)
            stale.locator('#save').click()
            stale.wait_for_function('() => document.querySelector("#status").textContent.startsWith("ذخیره نشد")')
            assert stale.locator('#draft').input_value()==unaffected
            stale.locator('#paragraph').select_option(index=0)
            assert stale.locator('#draft').input_value()==conflicting
            assert not stale.locator('#save').is_enabled()
            tab.locator('#paragraph').select_option(index=0)
            tab.locator('#draft').fill(late)
            tab.locator('#save').click()
            tab.wait_for_function('() => document.querySelector("#status").textContent === "در پروژه ذخیره شد."')
            reopened=context.new_page()
            reopened.goto(url)
            reopened.wait_for_function('() => !document.querySelector("#draft").disabled')
            assert reopened.locator('#draft').input_value()==late
            reopened.locator('#paragraph').select_option(index=1)
            assert reopened.locator('#draft').input_value()==second
            def fresh():
                page=context.new_page()
                page.goto(url)
                page.wait_for_function('() => !document.querySelector("#draft").disabled')
                return page
            a,b=fresh(),fresh()
            a.locator('#draft').fill(conflicting)
            body_from_b='این نثر از مرورگر دوم ذخیره شد.'
            b.locator('#draft').fill(body_from_b)
            b.locator('#save').click()
            b.wait_for_function('() => document.querySelector("#status").textContent === "در پروژه ذخیره شد."')
            saved_title='فصلِ یک: روشنایی می‌ماند (A5)'
            a.locator('#title-draft').fill(saved_title)
            a.locator('#save-title').click()
            a.wait_for_function('() => document.querySelector("#title-status").textContent === "عنوان در پروژه ذخیره شد."')
            assert a.locator('#draft').input_value()==conflicting
            assert a.locator('#chapter').inner_text()==saved_title
            a.locator('#save').click()
            a.wait_for_function('() => document.querySelector("#status").textContent.startsWith("ذخیره نشد")')
            assert a.locator('#draft').input_value()==conflicting
            a.close(run_before_unload=False); b.close(run_before_unload=False)

            c,d=fresh(),fresh()
            stale_title='این عنوان کهنه نباید جایگزین شود'
            c.locator('#title-draft').fill(stale_title)
            for title in ['عنوان گذرا',saved_title]:
                d.locator('#title-draft').fill(title)
                d.locator('#save-title').click()
                d.wait_for_function('() => document.querySelector("#chapter").textContent === '+json.dumps(title))
                d.wait_for_function('() => !document.querySelector("#title-draft").disabled')
            c.locator('#draft').fill(late)
            c.locator('#save').click()
            c.wait_for_function('() => document.querySelector("#status").textContent === "در پروژه ذخیره شد."')
            assert c.locator('#title-draft').input_value()==stale_title
            c.locator('#save-title').click()
            c.wait_for_function('() => document.querySelector("#title-status").textContent.startsWith("عنوان ذخیره نشد")')
            assert c.locator('#title-draft').input_value()==stale_title
            assert not c.locator('#save-title').is_enabled()
            final=fresh()
            assert final.locator('#chapter').inner_text()==saved_title
            assert final.locator('#draft').input_value()==late
            final.locator('#title-draft').fill('نباید با پیش‌نویس باز نشست بسته شود')
            assert not final.locator('#close-session').is_enabled()
            final.locator('#discard-title').click()
            final.locator('#close-session').click()
            final.wait_for_function('() => document.querySelector("#session-status").textContent === "نشست بسته شد."')
            assert final.locator('#draft').is_disabled()
            assert outgoing and all(u.startswith(base+'/') for u in outgoing)
            assert all(token not in u for u in outgoing)
            browser.close()
        assert server.wait(timeout=10)==0
        try:
            opener.open(urllib.request.Request(base+'/chapter',data=b'{}',headers=auth),timeout=2)
        except urllib.error.URLError:
            pass
        else:
            raise AssertionError('closed listener still accepted private requests')
        preview=cli('preview-html',project)
        assert all(t in preview for t in (saved_title,late,second,'This other chapter must remain separate.'))
        assert all(t not in preview for t in (conflicting,unaffected,stale_title,body_from_b))
        cli('export',project,'--word-contents')
        doc=next(project.glob('**/manuscript-with-contents.docx'))
        with zipfile.ZipFile(doc) as z:
            xml=z.read('word/document.xml').decode()
        w='{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
        doc_root=ET.fromstring(xml)
        text=lambda n: ''.join(x.text or '' for x in n.iter(w+'t'))
        paragraphs=list(doc_root.iter(w+'p'))
        assert all(any(t in text(n) for n in paragraphs) for t in (saved_title,late,second,'This other chapter must remain separate.'))
        assert all(all(t not in text(n) for n in paragraphs) for t in (conflicting,unaffected,stale_title,body_from_b))
        heading=next(n for n in paragraphs if text(n)==saved_title and n.find(f'{w}pPr/{w}pStyle') is not None
                     and n.find(f'{w}pPr/{w}pStyle').get(w+'val')=='Heading1')
        bookmark=heading.find(w+'bookmarkStart').get(w+'name')
        assert any(n.get(w+'anchor')==bookmark and text(n)==saved_title for n in doc_root.iter(w+'hyperlink'))
        assert any('TOC ' in (n.text or '') for n in doc_root.iter(w+'instrText'))

        print(f'Actual {engine}: paragraph and chapter title persist separately; stale paragraph draft and ABA title draft survive independent save+refresh and are rejected; Word headings/contents and HTML use the persisted title; {len(outgoing)} requests, all same-session loopback, no token in network URLs.')
    finally:
        server.terminate()
        server.wait(timeout=5)

    # Model a legitimate local folder move and restored copy, preserving project
    # ID and manuscript which are not sufficient to bind a live browser tab.
    import shutil
    server=subprocess.Popen([bin,'project','editor-probe',str(project),'1'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env={**os.environ,'NO_PROXY':'127.0.0.1'})
    try:
        assert 'private browser link' in server.stdout.readline()
        base,token=server.stdout.readline().strip().split('/#')
        auth={'Origin':base,'Sec-Fetch-Site':'same-origin','Content-Type':'application/json','X-Editor-Capability':token}
        moved=root/'moved-book'
        project.rename(moved)
        shutil.copytree(moved,project,copy_function=shutil.copy2)
        saved_files={str(f.relative_to(project)):f.read_bytes() for f in project.rglob('*') if f.is_file()}
        rejected('/chapter',auth,b'{}',410)
        assert server.wait(timeout=10)==0
        assert all((project/name).read_bytes()==data for name,data in saved_files.items())
        print('Explicit close retired the listener; an ordinary move and restored project copy could not retarget the original tab.')
    finally:
        server.terminate()
        server.wait(timeout=5)
