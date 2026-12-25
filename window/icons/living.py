"""Draws the living hog in all its moods, from the shapes of the logo, with Chrome:
python3 living.py. Makes living.png for the top of the window, living-page.png for its
own page, living-large.png for pictures to share and signs.png for the trophies. The
order is that of `Mood` in src/hogs.rs."""

import subprocess
import tempfile
from pathlib import Path

from PIL import Image

here = Path(__file__).resolve().parent
PINK, DARK, LIGHT, PLUM = "#FF5E6B", "#C41C3E", "#FF8A8F", "#4A0A33"
EAR = (
    f'<path d="M80 229L111 244C175 226 226 178 254 137L228 110Z" fill="{DARK}"/>'
    '<path d="M56 214C62 176 69 143 79 117C89 90 112 80 150 80C196 80 222 94 238 118C240 130 235 '
    f'138 226 146C182 186 135 214 84 232C66 236 54 230 56 214Z" fill="{PINK}"/>'
)
HEAD = (
    '<path d="M41 421C41 240 190 117 358.500 117S676 240 676 421C676 590 520 677 358.500 677S41 590 '
    f'41 421Z" fill="{PINK}"/>{EAR}<g transform="translate(717 0) scale(-1 1)">{EAR}</g>'
    f'<ellipse cx="358.500" cy="440" rx="240" ry="190" fill="{PLUM}"/>'
    f'<path d="M236 556V465a45 45 0 0 1 90 0V556ZM391 556V366a45 45 0 0 1 90 0V556Z" fill="{LIGHT}"/>'
)


def eyes(shape):
    return "".join(f'<g transform="translate({x} 208)">{shape}</g>' for x in (246, 471))


def curve(d):
    return f'<path d="{d}" fill="none" stroke="{PLUM}" stroke-width="17" stroke-linecap="round"/>'


awake = HEAD + eyes(f'<circle r="23" fill="{PLUM}"/><circle cx="8" cy="-8" r="7" fill="#FFF"/>')
asleep = HEAD + eyes(curve("M-30 -4Q0 24 30 -4"))
worried = (
    HEAD
    + eyes(f'<circle r="31" fill="#FFF"/><circle cy="6" r="17" fill="{PLUM}"/>')
    + curve("M205 162L268 140")
    + curve("M512 162L449 140")
    + '<path d="M620 150C620 150 575 215 575 246A45 45 0 0 0 665 246C665 215 620 150 620 150Z" '
    'fill="#7CC8FF" stroke="#FFF" stroke-width="9"/>'
)
party = HEAD + eyes(curve("M-30 14Q0 -26 30 14"))
foot = f'<ellipse cx="358" cy="628" rx="72" ry="50" fill="{PLUM}"/>'
body = (
    f'<ellipse cx="358" cy="340" rx="318" ry="296" fill="#F04A5B"/>'
    f'<ellipse cx="358" cy="372" rx="226" ry="226" fill="{LIGHT}"/>'
)
z = (
    f'<path d="M150 90H570L190 530H590" fill="none" stroke="{PLUM}" stroke-width="190" stroke-linejoin="round" stroke-linecap="round"/>'
    '<path d="M150 90H570L190 530H590" fill="none" stroke="#FFF" stroke-width="92" stroke-linejoin="round" stroke-linecap="round"/>'
)
moods = [awake, asleep, worried, party, body, foot, z]


def sheet(name, cell, parts, box):
    # Room above for the hat; the margins keep parts apart.
    cells = "".join(
        f'<svg x="{i * cell}" width="{cell}" height="{cell}" viewBox="{box}">{part}</svg>'
        for i, part in enumerate(parts)
    )
    wide = cell * len(parts)
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{cell}">{cells}</svg>'
    with tempfile.TemporaryDirectory() as folder:
        page = Path(folder) / "page.html"
        page.write_text(f'<body style="margin:0;background:none">{svg}')
        shot = Path(folder) / "shot.png"
        subprocess.run(
            ["google-chrome", "--headless", "--no-sandbox", "--hide-scrollbars",
             "--default-background-color=00000000", f"--window-size={wide},{cell}",
             f"--screenshot={shot}", page.as_uri()],
            check=True, capture_output=True,
        )  # fmt: skip
        picture = Image.open(shot).convert("RGBA").crop((0, 0, wide, cell))
        picture.quantize(256, method=Image.Quantize.FASTOCTREE).save(here / name, optimize=True)
    print(name, picture.size, (here / name).stat().st_size, "bytes")




def signs():
    """White signs for the trophies, in the order of `SIGNS` in src/hogs.rs."""
    word = (
        '<text x="50" y="70" font-family="Arial, Liberation Sans, sans-serif" font-weight="900" '
        'font-size="56" text-anchor="middle">{}</text>'
    )
    line = 'fill="none" stroke="#FFF" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"'
    drawn = [
        word.format("1M"),
        word.format("1B"),
        # A planet with its ring.
        f'<circle cx="50" cy="50" r="25"/><path d="M27 64C8 78 6 86 20 82C40 77 80 42 92 24C98 14 88 12 74 25" {line}/>',
        # A burger.
        '<path d="M12 44A38 30 0 0 1 88 44ZM12 68H88V72A14 14 0 0 1 74 86H26A14 14 0 0 1 12 72Z"/>'
        '<rect x="7" y="50" width="86" height="12" rx="6"/>',
        # The moon.
        '<path d="M60 8A43 43 0 1 0 92 66A36 36 0 0 1 60 8Z"/>',
        # The rising sun.
        f'<path d="M24 68A26 26 0 0 1 76 68Z"/><path d="M8 84H92M50 14V28M16 30L26 40M84 30L74 40" {line}/>',
        # A clock.
        f'<circle cx="50" cy="50" r="38" {line}/><path d="M50 26V52L66 62" {line}/>',
        # A flame.
        '<path d="M52 5C58 26 82 36 82 62A32 32 0 0 1 18 62C18 48 26 40 32 30C36 38 38 42 44 44C42 30 44 16 52 5Z"/>',
        # A rocket.
        '<path d="M50 4C66 18 70 36 68 62H32C30 36 34 18 50 4ZM28 46V68L12 78C12 62 16 54 28 46ZM72 46V68L88 78C88 '
        '62 84 54 72 46ZM40 68H60L50 96Z"/>',
        # A sunshade.
        f'<path d="M8 50A42 42 0 0 1 92 50C80 40 72 42 64 50C56 42 44 42 36 50C28 42 20 40 8 50Z"/><path d="M50 46V90" {line}/>',
        # A sprout.
        f'<path d="M50 54C50 28 32 18 10 20C10 42 24 56 50 54ZM54 42C54 22 70 12 90 14C90 34 76 46 54 42Z"/>'
        f'<path d="M50 50V90" {line}/>',
        # A crown.
        '<path d="M10 28L32 48L50 16L68 48L90 28L82 70H18ZM18 76H82V86H18Z"/>',
        word.format("$").replace("70", "74").replace("56", "72"),
        # A fence.
        '<path d="M14 32L24 18L34 32V88H14ZM40 32L50 18L60 32V88H40ZM66 32L76 18L86 32V88H66ZM6 42H94V52H6ZM6 66H94V76H6Z"/>',
        # A barn.
        '<path fill-rule="evenodd" d="M50 8L84 26L92 50V90H8V50L16 26ZM34 58V90H66V58ZM42 32V46H58V32Z"/>',
        # A fork and a knife.
        f'<path d="M20 12V34A12 12 0 0 0 44 34V12M32 12V90" {line.replace("9", "7", 1)}/>'
        '<path d="M66 90V8C82 14 86 34 82 56H74V90Z"/>',
    ]
    return [f'<g fill="#FFF">{sign}</g>' for sign in drawn]


def things():
    """What the hog can wear, by the keys in src/outfit.rs. Hats and glasses are drawn
    over the head, a ring over the
    body, and the others between the two or behind both."""
    gold, navy, white, red, teal, blue, straw = (
        "#F7D34E", "#2B3A8C", "#FFFFFF", "#E5383B", "#6FC7B7", "#9DB2FF", "#E9BC62",
    )  # fmt: skip
    edge = f'stroke="{PLUM}" stroke-width="10" stroke-linejoin="round" stroke-linecap="round"'
    flower = lambda x, y, r, c: "".join(  # noqa: E731
        f'<circle cx="{x + dx * r}" cy="{y + dy * r}" r="{r * 0.72}" fill="{c}"/>'
        for dx, dy in ((0, -1), (0.95, -0.31), (0.59, 0.81), (-0.59, 0.81), (-0.95, -0.31))
    ) + f'<circle cx="{x}" cy="{y}" r="{r * 0.6}" fill="{gold}"/>'
    leaf = lambda x, y, a: f'<ellipse cx="{x}" cy="{y}" rx="34" ry="15" transform="rotate({a} {x} {y})" fill="#3FA66B"/>'  # noqa: E731, E501
    lens = 'fill="#241B3A" stroke="#4A0A33" stroke-width="10"'
    return {
        "party": '<path d="M262 128L372 -70L462 124Q360 84 262 128Z" fill="#F7D34E"/>'
        '<path d="M299 62L339 -11L405 1L427 48Z" fill="#6FC7B7"/>'
        '<circle cx="372" cy="-70" r="32" fill="#9DB2FF"/>',
        "cap": f'<path d="M206 142C206 24 290 -22 366 -18C450 -14 514 44 512 142Q358 92 206 142Z" fill="{navy}"/>'
        f'<path d="M300 118C300 40 330 -4 362 -18C396 -4 420 40 420 116Q358 104 300 118Z" fill="#3F51B5"/>'
        f'<path d="M206 142Q358 92 512 142C600 150 640 176 640 196C560 176 460 168 366 172C300 174 236 170 206 142Z" fill="{gold}"/>'
        f'<circle cx="362" cy="-18" r="16" fill="{gold}"/>',
        "top-hat": f'<path d="M254 112L236 -92Q358 -122 480 -92L462 112Q358 78 254 112Z" fill="#2A2233"/>'
        f'<path d="M248 48Q358 14 468 48L462 112Q358 78 254 112Z" fill="{red}"/>'
        '<path d="M160 116Q358 44 556 116Q580 146 540 150Q358 92 176 150Q136 146 160 116Z" fill="#3A3046"/>',
        "space": f'<circle cx="358" cy="330" r="392" fill="{blue}" fill-opacity=".22" stroke="{white}" stroke-width="26"/>'
        f'<path d="M96 210A300 300 0 0 1 250 36" fill="none" stroke="{white}" stroke-width="26" stroke-linecap="round" opacity=".85"/>'
        f'<path d="M130 640Q358 742 586 640L570 706Q358 768 146 706Z" fill="{white}"/><circle cx="358" cy="708" r="20" fill="{red}"/>',
        "chef": f'<g fill="{white}"><circle cx="246" cy="4" r="76"/><circle cx="470" cy="4" r="76"/><circle cx="358" cy="-28" r="88"/>'
        '<path d="M232 30H484L472 140Q358 100 244 140Z"/></g>'
        '<path d="M242 92Q358 52 474 92L470 140Q358 100 246 140Z" fill="#DDE3F3"/>'
        '<path d="M310 20L314 70M406 20L402 70" stroke="#DDE3F3" stroke-width="10" stroke-linecap="round"/>',
        "nightcap": f'<path d="M204 134C216 10 320 -84 450 -62C580 -40 640 90 640 210C600 130 548 76 500 74Q520 100 516 134Q358 82 204 134Z" fill="#5B6BD6"/>'
        f'<g fill="{gold}"><circle cx="330" cy="28" r="14"/><circle cx="430" cy="-8" r="14"/><circle cx="410" cy="66" r="14"/><circle cx="556" cy="42" r="14"/></g>'
        f'<path d="M198 128Q358 70 520 128Q540 160 516 172Q358 116 204 172Q178 160 198 128Z" fill="{white}"/><circle cx="640" cy="222" r="36" fill="{white}"/>',
        "headphones": '<path d="M66 330C40 60 210 -14 358 -14S676 60 650 330" fill="none" stroke="#2A2233" stroke-width="40"/>'
        f'<rect x="8" y="270" width="92" height="190" rx="44" fill="{teal}" stroke="#2A2233" stroke-width="14"/>'
        f'<rect x="616" y="270" width="92" height="190" rx="44" fill="{teal}" stroke="#2A2233" stroke-width="14"/>',
        "headband": f'<path d="M132 182Q358 66 584 182L596 238Q358 118 120 238Z" fill="{red}"/>'
        f'<path d="M584 182L690 128L672 196L706 236L596 238Z" fill="#B9202E"/>'
        f'<path d="M358 40C370 66 398 80 398 112A40 40 0 0 1 318 112C318 92 332 84 340 70C346 80 350 82 354 84C350 68 350 54 358 40Z" fill="{gold}"/>',
        "flowers": leaf(196, 150, 150) + leaf(520, 150, 30) + leaf(278, 98, 160) + leaf(440, 98, 20)
        + flower(158, 168, 30, white) + flower(236, 118, 36, "#C58BFF") + flower(358, 88, 44, white)
        + flower(480, 118, 36, "#FFB03A") + flower(558, 168, 30, white),
        "crown": f'<path d="M204 134L180 -34L276 46L358 -84L440 46L536 -34L512 134Q358 84 204 134Z" fill="{gold}"/>'
        '<path d="M208 90Q358 40 508 90L512 134Q358 84 204 134Z" fill="#E3A92B"/>'
        f'<circle cx="180" cy="-38" r="20" fill="{red}"/><circle cx="358" cy="-86" r="22" fill="{blue}"/><circle cx="536" cy="-38" r="20" fill="{red}"/>'
        f'<ellipse cx="358" cy="86" rx="20" ry="15" fill="{red}"/>',
        "straw": f'<path d="M238 100C238 -6 300 -40 358 -40S478 -6 478 100Z" fill="{straw}"/>'
        f'<path d="M238 100C236 76 238 60 242 42Q358 74 474 42C478 60 480 76 478 100Z" fill="{red}"/>'
        f'<path d="M50 140C120 74 230 84 358 84S596 74 666 140C590 178 480 134 358 134S126 178 50 140Z" fill="#D9A648"/>'
        '<path d="M120 122Q230 100 358 108T596 122M282 10Q358 24 434 10" fill="none" stroke="#B98630" stroke-width="8" stroke-linecap="round"/>',
        "sunglasses": f'<path d="M148 170H346Q346 268 254 270Q160 268 148 170ZM370 170H568Q556 268 462 270Q370 268 370 170Z" {lens}/>'
        '<path d="M340 184Q358 172 376 184" fill="none" stroke="#4A0A33" stroke-width="16"/>'
        f'<path d="M184 190L238 190L206 238ZM406 190L460 190L428 238Z" fill="{white}" opacity=".35"/>',
        "monocle": f'<circle cx="471" cy="208" r="62" fill="{white}" fill-opacity=".28" stroke="{gold}" stroke-width="17"/>'
        f'<path d="M524 244C580 300 600 380 590 480" fill="none" stroke="{gold}" stroke-width="9" stroke-dasharray="2 15" stroke-linecap="round"/>',
        "cape": '<path d="M150 200Q358 120 566 200Q690 420 712 640Q640 600 590 650Q520 612 460 660Q358 620 256 660Q200 612 126 650Q80 600 4 640Q26 420 150 200Z" fill="#D7263D"/>'
        '<path d="M100 330Q60 460 56 606M616 330Q656 460 660 606" stroke="#A3142B" stroke-width="14" fill="none" stroke-linecap="round"/>',
        "scarf": f'<g transform="translate(0 -118)"><path d="M92 470Q358 640 624 470L646 540Q358 708 70 540Z" fill="{teal}"/>'
        f'<path d="M470 560L560 524L604 676L520 700Z" fill="#4FA898"/><path d="M526 698L520 716M556 690L554 710M586 682L586 700" stroke="#4FA898" stroke-width="12"/>'
        f'<path d="M170 512L152 578M270 548L262 616M380 560L384 626" stroke="{white}" stroke-width="16"/></g>',
        "bow-tie": f'<g transform="translate(0 -128)"><path d="M358 592L236 534Q214 596 236 662ZM358 592L480 534Q502 596 480 662Z" fill="{red}"/>'
        '<path d="M358 592L262 574M358 592L262 618M358 592L454 574M358 592L454 618" stroke="#A3142B" stroke-width="8"/>'
        '<rect x="330" y="564" width="56" height="58" rx="16" fill="#B9202E"/></g>',
        "swim-ring": f'<path d="M22 420A336 150 0 0 0 694 420" fill="none" stroke="{white}" stroke-width="104" stroke-linecap="round"/>'
        f'<path d="M22 420A336 150 0 0 0 694 420" fill="none" stroke="{red}" stroke-width="104" stroke-dasharray="86 92" stroke-dashoffset="-50"/>'
        '<path d="M40 392A330 140 0 0 0 676 392" fill="none" stroke="#FFF" stroke-width="12" opacity=".5" stroke-linecap="round"/>',
    }


ROOM = "-60 -120 837 837"
sheet("living.png", 80, moods, ROOM)
sheet("living-page.png", 240, moods, ROOM)
sheet("living-large.png", 480, moods, ROOM)
sheet("signs.png", 96, signs(), "-4 -4 108 108")
worn = things()
sheet("outfit.png", 80, worn.values(), ROOM)
(here / "outfit").mkdir(exist_ok=True)
for key, shape in worn.items():
    sheet(f"outfit/{key}.png", 480, [shape], ROOM)
