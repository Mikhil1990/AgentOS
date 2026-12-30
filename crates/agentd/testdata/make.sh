# Runs in the converters' sandbox, in a folder with these files. Makes the office files of the test.
set -e
mkdir -p /tmp/m && cp * /tmp/m && cd /tmp/m
o() { soffice -env:UserInstallation=file:///tmp/lo --headless --convert-to "$1" "$2" >&2; }
pandoc -s -f gfm+yaml_metadata_block full.md -o full.docx
pandoc -s -f gfm+yaml_metadata_block full.md -o full.odt
pandoc -s -f gfm+yaml_metadata_block full.md --pdf-engine=typst -V mainfont='Libertinus Serif' -o full.pdf
o odt office.fodt; o docx office.fodt; o doc office.fodt; o rtf office.fodt
o odt tables.fodt; o docx tables.fodt
o ods book.fods; o xlsx book.fods; o xls book.fods
mkdir -p w/_rels w/word
cp word.xml w/word/document.xml; cp word-styles.xml w/word/styles.xml
echo '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>' > 'w/[Content_Types].xml'
echo '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>' > w/_rels/.rels
mkdir w/word/_rels; echo '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>' > w/word/_rels/document.xml.rels
(cd w && zip -q -r ../word.docx .)
head -c 3000 full.docx > broken.docx
pdftoppm -r 60 -png full.pdf page
printf '#set page(width: 200pt, height: 200pt)\n#image("%s")\n' "$(ls page*.png | head -1)" > scan.typ && typst compile scan.typ scan.pdf
for i in full.docx full.odt full.pdf office.odt office.docx office.doc office.rtf tables.odt tables.docx book.ods book.xlsx book.xls word.docx broken.docx scan.pdf; do cp $i /tmp/out/; done
