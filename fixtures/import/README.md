# Import fixtures

Synthetic files for the table import. They hold made-up payments only.

- `zahlungen.fods`: written by hand as a flat OpenDocument spreadsheet. Two sheets; the first has a header row, date cells, currency cells with a German format, two formula cells (one with a result of more than two decimal places), a hidden row, a blank row, a merged cell, a cell with two paragraphs and one with two spaces in a row.
- `zahlungen.ods`: `zahlungen.fods` saved as ODS by LibreOffice 25.2.7.2: `soffice --headless --convert-to ods zahlungen.fods`
- `zahlungen.xlsx`: `zahlungen.fods` saved as an Excel workbook by the same LibreOffice: `soffice --headless --convert-to xlsx zahlungen.fods`. The import refuses it with a hint to save as ODS or CSV.
- `zahlungen.csv`: the first sheet of `zahlungen.fods` exported by the same LibreOffice as CSV with semicolons, UTF-8 and "save cell content as shown": `soffice --headless --convert-to 'csv:Text - txt - csv (StarCalc):59,34,76,1,,0,false,true,true' zahlungen.fods`

The tests in `src/import/ods.rs` read the ODS and the CSV file and expect the same table and the same payments from both. The files keep their exact bytes (see `.gitattributes`).
