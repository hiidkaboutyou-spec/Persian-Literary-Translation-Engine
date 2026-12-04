"""Private synthetic end-to-end check of the checked title/prose path."""
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile
from playwright.sync_api import sync_playwright

binary, chrome, repo = map(Path, sys.argv[1:])
fixture = repo / 'engine/crates/project-engine/tests/fixtures/cycle14-inline-edit.epub'
xhtml = '{http://www.w3.org/1999/xhtml}'
ops = '{http://www.idpf.org/2007/ops}'
published_title = 'فصلِ یک: روشنایی می‌ماند (A5)'
paragraph = 'شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> فکر می‌کند.'
visible = 'شیرین به یادداشت و قول قدیمی فکر می‌کند.'

def check_documents(file, wanted_title):
    with ZipFile(fixture) as source, ZipFile(file) as output:
        for path in ('EPUB/style.css', 'EPUB/pixel.png'):
            assert source.read(path) == output.read(path)
        doc = ET.fromstring(output.read('EPUB/chapter.xhtml'))
        nav = ET.fromstring(output.read('EPUB/nav.xhtml'))
        assert doc.findtext('.//' + xhtml + 'h1') == wanted_title
        toc = next(x for x in nav.iter(xhtml + 'nav') if x.attrib.get(ops + 'type') == 'toc')
        hrefs = [x.get('href') for x in toc.iter(xhtml + 'a')]
        label = next(x for x in toc.iter(xhtml + 'a') if x.get('href') == 'chapter.xhtml')
        assert ''.join(label.itertext()) == wanted_title
        if wanted_title != 'Chapter One':
            line = next(p for p in doc.iter(xhtml + 'p') if ''.join(p.itertext()) == visible)
            assert [(n.tag, n.get('href'), ''.join(n.itertext())) for n in line] == [
                (xhtml + 'a', '#note', 'یادداشت'), (xhtml + 'em', None, 'قول قدیمی')]
        return hrefs

with tempfile.TemporaryDirectory(prefix='synthetic-browser-epub-') as tmp:
    project = Path(tmp) / 'book'
    cli = lambda *args: subprocess.check_output([binary, 'project', *map(str, args)], text=True)
    cli('create', project, '--name', 'Synthetic Browser EPUB Title')
    cli('import', project, fixture)
    cli('analyze', project)
    cli('translate', project, '--provider', 'echo')
    original = fixture.read_bytes()
    target = project / 'exports/manuscript.epub'
    cli('export', project, '--export-format', 'epub')
    original_hrefs = check_documents(target, 'Chapter One')
    server = subprocess.Popen([binary, 'project', 'editor-probe', project, '1'], stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True)
    try:
        assert 'private browser link' in server.stdout.readline()
        url = server.stdout.readline().strip()
        assert re.fullmatch(r'http://127\.0\.0\.1:[0-9]+/#[a-f0-9]{64}', url)
        base = url.split('/#')[0]
        requests = []
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=chrome, headless=True, chromium_sandbox=True, args=[
                '--disable-background-networking', '--disable-component-update',
                '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1', '--no-proxy-server'])
            context = browser.new_context()
            context.route('**/*', lambda route: route.continue_() if route.request.url.startswith(base + '/') else route.abort())
            context.on('request', lambda r: requests.append(r.url))
            tab = context.new_page()
            with tab.expect_response(lambda r: r.url == base + '/chapter') as result:
                tab.goto(url)
            snapshot = result.value.json()
            index = next(i for i, p in enumerate(snapshot['paragraphs']) if '<m1>old promise</m1>' in p['translated'])
            tab.wait_for_function('() => !document.querySelector("#draft").disabled')
            tab.locator('#paragraph').select_option(index=index)
            tab.locator('#draft').fill(paragraph)
            tab.locator('#title-draft').fill(published_title)
            tab.locator('#save-title').click()
            tab.wait_for_function('() => document.querySelector("#title-status").textContent === "عنوان در پروژه ذخیره شد."')
            assert tab.locator('#draft').input_value() == paragraph
            tab.locator('#save').click()
            tab.wait_for_function('() => document.querySelector("#status").textContent === "در پروژه ذخیره شد."')
            assert tab.locator('#chapter').inner_text() == published_title
            tab.locator('#close-session').click()
            tab.wait_for_function('() => document.querySelector("#session-status").textContent === "نشست بسته شد."')
            browser.close()
        assert requests and all(u.startswith(base + '/') for u in requests)
        assert server.wait(timeout=10) == 0
        cli('export', project, '--export-format', 'epub')
        first = target.read_bytes()
        cli('export', project, '--export-format', 'epub')
        assert target.read_bytes() == first
        assert check_documents(target, published_title) == original_hrefs
        assert fixture.read_bytes() == original
        subprocess.run(['unshare','--user','--map-current-user','--net','bash',
                        repo / 'tools/epubcheck-validator/validate.sh', target,'--failonwarnings'],
                       check=True, env=os.environ.copy())
        print('Actual browser check: persisted Persian title and marked paragraph reached EPUB heading and contents; original links, media and source bytes intact; exact re-export and zero EPUBCheck warnings.')
    finally:
        server.terminate()
        server.wait(timeout=5)
