"""把公开的词表和例句整理成卡片。输出就在这个目录里，程序会内置一份，也会从线上更新。

用法: uv run --with fugashi --with unidic-lite python build.py <下载目录>

下载目录里要有（来源和授权见 README.md）：
  n1.csv … n5.csv   open-anki-jlpt-decks 的 src/
  ecdict.csv        ECDICT
  jpn.bz2 eng.bz2   Tatoeba 的 per_language/{jpn,eng}/*_sentences.tsv.bz2

每行一张卡：单词、读音、例句、例句在 Tatoeba 的编号，用 Tab 隔开，第一行是栏名。
例句找不到就不收这个词：词表里的错字也会因此被筛掉。
"""
import bz2
import collections
import csv
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
HEAD = "word\treading\texample\tsource"
KANJI = re.compile(r"[一-龯々]")
KANA = re.compile(r"[ぁ-ゖァ-ヺー]+")

# 不适合突然出现在桌面上的句子
BAD_JA = re.compile(r"殺|死|自殺|強姦|レイプ|セックス|性交|売春|裸|おっぱい|乳房|ペニス|勃起|オナニー|麻薬|血まみれ|くそ|クソ|糞|ちんこ|まんこ|バカ|馬鹿|ナチ|ヒトラー|テロ|虐殺|爆弾|拷問|黒人|白人|ユダヤ|堕胎|中絶|癌|ガン")
BAD_EN = re.compile(
    r"\b(kill\w*|murder\w*|suicid\w*|rap(e|ed|ist|ing)|sex\w*|porn\w*|naked|nude|breasts?|penis|vagina|fuck\w*|shit\w*|bitch\w*|bastards?|damn\w*|ass|asshole|whores?|"
    r"prostitut\w*|slut\w*|drugs?|cocaine|heroin|nazis?|hitler|terroris\w*|massacre\w*|bomb\w*|tortur\w*|negro\w*|blacks|jews?|jewish|muslims?|abortion\w*|cancer|died?|dead|corpse\w*|hang(ed)? himself|crap|"
    r"islam\w*|israel\w*|palestin\w*|zionis\w*|trump|putin|genocid\w*|slaves?|slavery|gay|lesbian\w*|condoms?|orgasm\w*|masturbat\w*|incest|pedophil\w*)\b",
    re.I,
)


def sentences(path):
    with bz2.open(path, "rt", encoding="utf-8") as f:
        for line in f:
            number, _, text = line.rstrip("\n").split("\t")
            yield number, text.strip()


def pick(found, used, best):
    """挑长度最合适的例句，同一句尽量不重复用。"""
    return min(found, key=lambda s: (used[s[0]] * 6 + abs(len(s[1]) - best) + s[2], int(s[0])))


def write(name, cards):
    rows = ["\t".join(c) for c in cards]
    assert all(r.count("\t") == 3 for r in rows)
    (HERE / f"{name}.tsv").write_text(HEAD + "\n" + "\n".join(rows) + "\n", encoding="utf-8")
    print(name, len(rows))


# ---------------- 日语 ----------------

def kata(s):
    return "".join(chr(ord(c) + 0x60) if "ぁ" <= c <= "ゖ" else c for c in s)


def words(path):
    """词表里的一格可能写了好几种说法，只取第一种。"""
    for r in csv.DictReader(path.open(encoding="utf-8")):
        word, reading = (re.split(r"[;；、,/／・ 　]|[（(]", r[k].strip().strip("～〜~"))[0] for k in ("expression", "reading"))
        if len(word) > 1 or KANJI.search(word):
            yield word, reading if KANA.fullmatch(reading) else ""


def japanese(raw):
    import fugashi

    tagger = fugashi.Tagger()
    levels = {n: list(words(raw / f"n{n}.csv")) for n in (5, 4, 3, 2, 1)}
    wanted = collections.defaultdict(list)      # 词 → 例句；读音也要对得上
    keys = {(w, kata(r or w)) for n in (3, 2, 1) for w, r in levels[n]}
    for number, text in sentences(raw / "jpn.bz2"):
        if not 8 <= len(text) <= 26 or text[-1] not in "。？！" or BAD_JA.search(text) or re.search(r"[A-Za-zＡ-Ｚａ-ｚ「」『』]", text):
            continue
        tokens = [(t.surface, t.feature.orthBase or t.surface, t.feature.kana or t.surface, t.feature.kanaBase or t.surface) for t in tagger(text)]
        for i in range(len(tokens)):
            surface = kana = ""
            for t in tokens[i:i + 5]:
                # 前面几节按原样，最后一节还原成词典里的样子
                for key, inflected in (((surface + t[0], kana + t[2]), 0), ((surface + t[1], kana + t[3]), 1)):
                    if key in keys and (not wanted[key] or wanted[key][-1][0] != number):
                        wanted[key].append((number, text, inflected))
                surface, kana = surface + t[0], kana + t[2]
    seen = {w for n in (5, 4) for w, _ in levels[n]}    # 太简单的不要
    used = collections.Counter()
    for n in (3, 2, 1):
        cards = []
        for word, reading in levels[n]:
            found = wanted.get((word, kata(reading or word)))
            if word in seen or not found:
                continue
            seen.add(word)
            number, text, _ = pick(found, used, 15)
            used[number] += 1
            cards.append((word, "" if kata(reading) == kata(word) else reading, text, number))
        write(f"ja-n{n}", cards)


# ---------------- 英语 ----------------

LEVELS = (("en-1", {"zk", "gk"}), ("en-2", {"cet4", "cet6"}), ("en-3", {"toefl", "ielts"}), ("en-4", {"gre"}))


def english(raw):
    levels, forms = collections.defaultdict(list), collections.defaultdict(set)
    with (raw / "ecdict.csv").open(encoding="utf-8") as f:
        for r in csv.DictReader(f):
            word, tags = r["word"], set(r["tag"].split())
            shapes = dict(x.split(":", 1) for x in r["exchange"].split("/") if ":" in x)
            if not tags or not re.fullmatch(r"[a-z]{3,}", word) or shapes.get("0", word) != word or BAD_EN.search(word):
                continue
            common = int(r["frq"] or 0)
            if 0 < common <= 600:       # the、have 这种不用学
                continue
            level = next((name for name, own in LEVELS if tags & own), None)
            if level:
                sound = r["phonetic"].translate(str.maketrans({"ә": "ə", "'": "ˈ", ",": "ˌ", ":": "ː", ".": "ˌ", "\t": " "})).strip()
                levels[level].append((word, f"/{sound}/" if sound else ""))
                forms[word].add((word, 0))
                for k in "pdi3s":
                    if k in shapes:
                        forms[shapes[k].lower()].add((word, 5))
    found = collections.defaultdict(list)
    for number, text in sentences(raw / "eng.bz2"):
        if not 20 <= len(text) <= 75 or text[-1] not in ".?!" or not text.isascii() or '"' in text or BAD_EN.search(text):
            continue
        penalty = 12 if re.search(r"\b(Tom|Mary|Sami|Layla|Ziri|Yanni|Skura|Mennad|Boston)\b", text) else 0
        # 大写开头的可能是人名地名；句首的不算
        tokens = re.findall(r"[A-Za-z]+(?:'[a-z]+)?", text)
        for i, token in enumerate(tokens):
            if i and token[0].isupper():
                continue
            for word, cost in forms.get(token.lower(), ()):
                if len(found[word]) < 400:
                    found[word].append((number, text, penalty + cost))
    used = collections.Counter()
    for name, _ in LEVELS:
        cards = []
        for word, sound in levels[name]:
            if word in found:
                number, text, _ = pick(found[word], used, 42)
                used[number] += 1
                cards.append((word, sound, text, number))
        write(name, cards)


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    japanese(folder)
    english(folder)
