"""Synthetic, local-only reader acceptance documents. No user documents."""
from pathlib import Path
from io import BytesIO

from PIL import Image, ImageDraw
from pypdf import PdfWriter
from pypdf.generic import (
    ArrayObject, DecodedStreamObject, DictionaryObject, NameObject,
    NumberObject, TextStringObject,
)

ROOT = Path(__file__).parent
FIXTURES = ROOT / "fixtures"
FIXTURES.mkdir(parents=True, exist_ok=True)


def text_pdf(name, count=18, encrypted=False):
    writer = PdfWriter()
    font = writer._add_object(DictionaryObject({
        NameObject('/Type'): NameObject('/Font'),
        NameObject('/Subtype'): NameObject('/Type1'),
        NameObject('/BaseFont'): NameObject('/Helvetica'),
    }))
    chinese = writer._add_object(DictionaryObject({
        NameObject('/Type'): NameObject('/Font'),
        NameObject('/Subtype'): NameObject('/Type0'),
        NameObject('/BaseFont'): NameObject('/STSong-Light'),
        NameObject('/Encoding'): NameObject('/UniGB-UCS2-H'),
        NameObject('/DescendantFonts'): ArrayObject([writer._add_object(DictionaryObject({
            NameObject('/Type'): NameObject('/Font'),
            NameObject('/Subtype'): NameObject('/CIDFontType0'),
            NameObject('/BaseFont'): NameObject('/STSong-Light'),
            NameObject('/FontDescriptor'): writer._add_object(DictionaryObject({
                NameObject('/Type'): NameObject('/FontDescriptor'),
                NameObject('/FontName'): NameObject('/STSong-Light'),
                NameObject('/Flags'): NumberObject(6),
                NameObject('/FontBBox'): ArrayObject([NumberObject(n) for n in (-25, -254, 1000, 880)]),
                NameObject('/Ascent'): NumberObject(880),
                NameObject('/Descent'): NumberObject(-120),
                NameObject('/CapHeight'): NumberObject(880),
                NameObject('/ItalicAngle'): NumberObject(0),
                NameObject('/StemV'): NumberObject(80),
            })),
            NameObject('/CIDSystemInfo'): DictionaryObject({
                NameObject('/Registry'): TextStringObject('Adobe'),
                NameObject('/Ordering'): TextStringObject('GB1'),
                NameObject('/Supplement'): NumberObject(4),
            }),
        }))]),
    }))
    for number in range(1, count + 1):
        page = writer.add_blank_page(width=612, height=792)
        page[NameObject('/Resources')] = DictionaryObject({
            NameObject('/Font'): DictionaryObject({NameObject('/F1'): font, NameObject('/CN'): chinese}),
        })
        lines = [
            f'CONVIA READER - PAGE {number:02}',
            'Local reading, clear navigation, preserved position.',
            f'This is synthetic test page {number} of {count}.',
        ]
        if number in (2, 7, 12):
            lines.append(f'needle search result on page {number}')
        lines += [f'Reading line {line:02}. Content remains inside this local document.' for line in range(1, 21)]
        content = '0.12 0.21 0.19 rg\nBT /F1 22 Tf 48 730 Td (' + lines[0] + ') Tj ET\n'
        content += 'BT /F1 12 Tf 48 688 Td 22 TL\n'
        content += '\n'.join(f'({line}) Tj T*' for line in lines[1:]) + '\nET\n'
        if number in (3, 10):
            content += f'BT /CN 18 Tf 48 90 Td <{"本地阅读测试".encode("utf-16-be").hex()}> Tj ET\n'
        stream = DecodedStreamObject()
        stream.set_data(content.encode('ascii'))
        page[NameObject('/Contents')] = writer._add_object(stream)
    first = writer.add_outline_item('Getting started', 0)
    writer.add_outline_item('Document controls', 1, parent=first)
    second = writer.add_outline_item('Reading and search', min(5, count - 1))
    writer.add_outline_item('Search destinations', min(6, count - 1), parent=second)
    writer.add_outline_item('Appendix', min(13, count - 1))
    writer.add_metadata({'/Title': 'Convia synthetic acceptance fixture', '/Author': 'Local test'})
    if encrypted:
        writer.encrypt('reader-test')
    with (FIXTURES / name).open('wb') as output:
        writer.write(output)


text_pdf('reading.pdf')
text_pdf('second.pdf', 4)
text_pdf('protected.pdf', 3, encrypted=True)
text_pdf('long.pdf', 120)
image = Image.new('RGB', (612, 792), '#ffffff')
ImageDraw.Draw(image).text((40, 100), 'SCANNED PAGE - image only, no text layer', fill='#172c25')
image.save(FIXTURES / 'scanned.pdf', 'PDF')
(FIXTURES / 'broken.pdf').write_bytes(b'%PDF-1.7\nthis is not a PDF document\n')
(FIXTURES / 'notes.md').write_text('# Local notes\n\n## Section two\n\nA **Markdown** document with needle.\n\n| A | B |\n|---|---|\n| one | two |\n', encoding='utf-8')
print('Created', len(list(FIXTURES.iterdir())), 'synthetic reader fixtures in', FIXTURES)
