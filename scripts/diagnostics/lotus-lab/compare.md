# Offline report comparison

Run in Windows PowerShell 5.1 with two saved plain-text `lab.ps1 report` outputs:

```powershell
.\compare.ps1 -Baseline 'baseline.txt' -Guest 'guest.txt'
```

The first report should describe the six-component baseline and the second a trial with one extra component. The script reads only these files and prints fixed summary values; it does not print file paths or report logs. Unrecognized component names are shown as `other`. Monitor counts are service/Win32; capture counts are ready/total.

`indeterminate` includes missing or duplicate summary lines, skipped or failed checks, extra sessions, dropped events, errors, and a mismatch in the expected component counts. A complete comparison is only a summary of the observations, not a readiness or safety conclusion. `ended` combines a stop and a failure; `dropped` only says whether any observed event reported dropped writes. Neither establishes a loss count or a successful stop. The report itself can omit events and cannot prove that two runs differ only in the extra component.
