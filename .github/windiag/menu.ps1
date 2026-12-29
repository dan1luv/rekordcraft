# The window menu by keyboard: select all, then Track > Export Track > the drive.
[System.Windows.Forms.SendKeys]::SendWait('^a'); Start-Sleep 1; Shot 1
[System.Windows.Forms.SendKeys]::SendWait('{F10}'); Start-Sleep 1
[System.Windows.Forms.SendKeys]::SendWait('{RIGHT}{RIGHT}{DOWN}'); Start-Sleep 1; Shot 2
[System.Windows.Forms.SendKeys]::SendWait('{UP}{UP}{UP}{UP}{UP}'); Start-Sleep 1; Shot 3
[System.Windows.Forms.SendKeys]::SendWait('{RIGHT}'); Start-Sleep 1; Shot 4
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 2; Shot 5
