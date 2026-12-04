// Dev-only template for the fixed, generated comparison fixture.
#let data = json("book.json")
#let profile = sys.inputs.at("profile", default: "a5")
#let arabic-face = sys.inputs.at("arabic-face", default: "Vazirmatn NL")
#if profile not in ("a5", "iso-b5") { panic("paper must be A5 or ISO B5") }
#if arabic-face not in ("Vazirmatn NL", "Noto Sans Arabic") { panic("unmeasured Arabic face") }
#set document(title: data.title)
#set page(paper: profile, margin: (inside: 20mm, outside: 15mm, top: 17mm, bottom: 17mm))
#set text(font: (arabic-face, "Libertinus Serif"), fallback: false, lang: "fa", dir: rtl, size: 12pt)
#set par(justify: false, leading: .75em, spacing: .7em)
#heading(level: 1, data.title)
#for (i, chapter) in data.chapters.enumerate() {
  if i > 0 { pagebreak() }
  heading(level: 2, chapter.title)
  for prose in chapter.paragraphs {
    par(prose)
  }
}
