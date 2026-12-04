from pathlib import Path
import json
import os
import re
import subprocess as sp
import sys
# Only this built-in fixture flows through the CLI; never accept source manuscripts.
mode = sys.argv[3] if len(sys.argv) == 4 else None
if len(sys.argv) not in (3, 4) or mode not in (None, "--comparison-inputs", "--print-book"):
    raise SystemExit(
        "usage: make-fixtures.py <local literary-engine> <new work directory> "
        "[--comparison-inputs | --print-book]"
    )
comparison = mode == "--comparison-inputs"
exe = str(Path(sys.argv[1]).resolve(strict=True))
root = Path(sys.argv[2]).resolve()
root.mkdir(mode=0o700, parents=False, exist_ok=False)
(root / "home").mkdir(mode=0o700)
env = {"HOME": str(root / "home"), "PATH": os.environ.get("PATH", "")}
src = root / "book.md"
proj = root / "book-project"

def cli(*args):
    return sp.check_output([exe, "project", *map(str, args)], text=True, env=env)

def write(path,text):
    path.write_text(text,encoding='utf-8')
anchors = {
    'first': 'به باغ می‌رود.',
    'mixed': 'نشانی https://example.com/rights-safe و editor@example.org.',
    'kasra': 'پایانِ باغ روشن.',
    'marks': 'مُحَمَّد در باغ است.',
    'numbers': 'فصل دوم: کتابِ تازه، سال ۱۴۰۵ (ISBN 978-0-306-40615-7).',
    'trailing': 'ویرایشِ نهایی رسید؛ نسخهٔ بازبینی می‌ماند.',
}
filler = [
 'شیرین از ایوان گذشت و به باغ رسید. شاخه‌های نارون در نور عصر آرام تکان می‌خوردند. دفتر کوچک را باز کرد و پیش از آن‌که جمله‌ای بنویسد، صدای آب را شنید.',
 'هنوز به قرار نرسیده بودند. فرهاد کنار پنجره ایستاد و به فکر راه برگشت افتاد. این بار جمله‌ها را آهسته‌تر می‌خواند، تا هیچ کلمه‌ای از خاطرش دور نماند.',
 'نه کسی عجله‌ای داشت و نه چراغی خاموش شده بود. مسیر کوتاه بود و گفت‌وگو طول کشید. وقتی برگشتند، روی میز یک برگ کاغذ ساده منتظرشان بود.',
]
chapters = [
 ['English clipboard control',anchors['first'],anchors['mixed'],anchors['kasra'],anchors['marks']]
 + [filler[i%3] for i in range(10)],
 [anchors['numbers'],filler[0],anchors['trailing']] + [filler[i%3] for i in range(11)],
]
source=[]
for i,chapter in enumerate(chapters,1):
    source.append(f'# Chapter {i}')
    source.extend(f'The fictional garden continued in chapter {i}, entry {j+1}.' for j in range(len(chapter)))
write(src,'\n\n'.join(source)+'\n')
cli('create',proj,'--name','آزمون ساختگی کتاب')
cli('import',proj,src)
cli('analyze',proj)
cli('translate',proj,'--provider','echo')
for i,new_texts in enumerate(chapters,1):
    editor = root/f'editor-{i}.html'
    cli('editor-html',proj,i,editor)
    data = json.loads(re.search(r'<script id="snapshot" type="application/json">(.*?)</script>',
                     editor.read_text(encoding='utf-8'),re.S)[1])
    if len(data["paragraphs"]) != len(new_texts):
        raise RuntimeError("chapter projection changed the expected synthetic paragraph count")
    for para,new in zip(data['paragraphs'],new_texts):
        patch = root/'draft.json'
        write(patch,json.dumps(dict(version=1,project_id=data['project_id'],
          chapter_index=data['chapter_index'],paragraph_id=para['paragraph_id'],
          basis=para['basis'],new_text=new),ensure_ascii=False))
        cli('editor-apply',proj,patch)
if comparison:
    # Reread the persisted, checked edits; do not construct alternate renderer
    # inputs from the expected strings or apply a second text-normalization pass.
    saved = []
    for i, expected in enumerate(chapters, 1):
        fresh = root / f"snapshot-{i}.html"
        cli("editor-html", proj, i, fresh)
        data = json.loads(re.search(
            r'<script id="snapshot" type="application/json">(.*?)</script>',
            fresh.read_text(encoding="utf-8"), re.S,
        )[1])
        actual = [paragraph["translated"] for paragraph in data["paragraphs"]]
        if actual != expected:
            raise RuntimeError("comparison draft does not match the saved synthetic chapter")
        saved.append({"title": data["title"], "paragraphs": actual})
    write(root / "book.json", json.dumps({
        "title": "آزمون ساختگی کتاب",
        "chapters": saved,
    }, ensure_ascii=False))
    cli("export", proj, "--word-contents")
    docs = list(proj.glob("**/manuscript-with-contents.docx"))
    if len(docs) != 1:
        raise RuntimeError("expected exactly one canonical synthetic Word export")
    (root / "synthetic-book.docx").write_bytes(docs[0].read_bytes())
    # Expectations are fixed independently of the files under review. Reuse
    # each exact anchor and negative control, changing only page/font metadata.
    fixture = json.loads((Path(__file__).parent / "fixtures" / "compact-paperback.json").read_text(
        encoding="utf-8",
    ))
    expected_runs = {
        "docx-a4-libreoffice": (6, 2, {1: 3, 3: 5}, [
            "NotoSansArabic-Regular", "NotoSansArabic-Bold", "NotoSans-Regular", "NotoSans-Bold",
        ]),
        "typst-a5": (4, 3, {1: 1, 3: 3}, ["Vazirmatn-NL-Regular", "Vazirmatn-NL-Bold"]),
        "typst-iso-b5": (2, 3, {1: 1, 3: 2}, ["Vazirmatn-NL-Regular", "Vazirmatn-NL-Bold"]),
    }
    for name in ("typst-a5", "typst-iso-b5"):
        pages, outline, locations, _ = expected_runs[name]
        expected_runs[name + "-noto"] = (
            pages, outline, locations, ["NotoSansArabic-Regular", "NotoSansArabic-Bold"],
        )
    for name, (pages, outline, locations, fonts) in expected_runs.items():
        candidate = dict(
            fixture, id=name, pages=pages, outline_minimum=outline, fonts=fonts,
            positive=[dict(anchor, page=locations[anchor["page"]]) for anchor in fixture["positive"]],
        )
        write(root / (name + ".json"), json.dumps(candidate, ensure_ascii=False))
    print("Created comparison inputs from the saved synthetic book; no renderer ran.")
    raise SystemExit(0)

chapter_layout = ["--chapter-layout", "print-book"] if mode == "--print-book" else []
# Fixed expectations, not counts/locations learned from the PDF under test.
print_expectations = {
    "compact-paperback": (5, 420, 595, 4),
    "large-reading": (7, 499, 709, 5),
}
for profile in ('compact-paperback','large-reading'):
    raw = cli('preview-html',proj,'--print-profile',profile,'--font-profile','vazirmatn', *chapter_layout)
    if 'dir="rtl"' not in raw or 'font-src data:' not in raw:
        raise RuntimeError("expected right-to-left preview with a local embedded font")
    if mode == "--print-book" and (
        raw.count('data-print-chapter="new-page"') != 2 or 'print-book-cover' not in raw
    ):
        raise RuntimeError("expected a cover and two actual print chapter openings")
    for needle in ["editor@example.org", "می‌رود", "پایانِ", "مُحَمَّد", "بازبینی"]:
        if needle not in raw:
            raise RuntimeError("an expected synthetic source anchor is missing from preview")
    write(root/f'{profile}.html',raw)
    if mode == "--print-book":
        base = json.loads((Path(__file__).parent / "fixtures" / f"{profile}.json").read_text(
            encoding="utf-8",
        ))
        pages, width, height, chapter_two = print_expectations[profile]
        positions = {1: 2, 3: chapter_two}
        manifest = dict(base, id=f"{profile}-print-book", pages=pages,
                        positive=[dict(anchor, page=positions[anchor["page"]])
                                  for anchor in base["positive"]],
                        print_layout={"width_pt": width, "height_pt": height, "outline": [
                            {"title": "آزمون ساختگی کتاب", "page": 1},
                            {"title": "Chapter 1", "page": 2},
                            {"title": "Chapter 2", "page": chapter_two},
                        ]})
        write(root / f"{profile}-review.json", json.dumps(manifest, ensure_ascii=False))

print('Created disposable synthetic project and two canonical HTML previews.')
