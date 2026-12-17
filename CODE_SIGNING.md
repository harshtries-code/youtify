# Windows signing status

Youtify 0.4.2 for Windows is unsigned. Windows may show an unknown publisher warning. Get the installer or portable ZIP from [Youtify Releases](https://github.com/harshtries-code/youtify/releases).

From the folder containing your download, run the matching PowerShell command.

```powershell
Get-FileHash .\youtify-setup-0.4.2.exe -Algorithm SHA256
Get-FileHash .\youtify-portable-0.4.2.zip -Algorithm SHA256
```

Compare the entire hash with the matching filename in `SHA256SUMS.txt` on the release page. If it differs, discard the file. A matching hash checks the download against the published file. It does not verify the publisher's identity.

For future signed builds, configure a project signing identity, review the [artifact templates](.signpath/README.md), and verify both the application and installer signatures. Keep keys outside the repository.
