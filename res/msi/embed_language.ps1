# Puts a second language into an MSI, so one installer serves both.
#
#   embed_language.ps1 -Base en-us\Package.msi -Language de-de\Package.msi
#
# Windows Installer applies a language transform stored inside an MSI by
# itself when the transform's name is the language ID of the user's Windows
# and the package lists that ID. The script
#   1. gives the language MSI the base's product code, so the installed
#      product is the same whatever language it was installed in,
#   2. writes what differs (the texts) into a transform,
#   3. stores the transform in the base MSI under the language ID,
#   4. adds the ID to the languages the base MSI lists,
#   5. checks the result: the stored transform turns the base into the
#      language MSI's language and changes texts.
# Run it before the MSI is signed. The language MSI isn't changed.

param(
    [Parameter(Mandatory = $true)][string]$Base,
    [Parameter(Mandatory = $true)][string]$Language
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$installer = New-Object -ComObject WindowsInstaller.Installer

# PowerShell wraps values that pass through a function; COM wants them bare.
function Get-Bare([object[]]$arguments) {
    , @($arguments | ForEach-Object { if ($_ -is [psobject]) { $_.PSObject.BaseObject } else { $_ } })
}
function Invoke-Com($object, [string]$name, [object[]]$arguments = @()) {
    $object.GetType().InvokeMember($name, 'InvokeMethod', $null, $object, (Get-Bare $arguments))
}
function Get-Com($object, [string]$name, [object[]]$arguments = @()) {
    $object.GetType().InvokeMember($name, 'GetProperty', $null, $object, (Get-Bare $arguments))
}
function Set-Com($object, [string]$name, [object[]]$arguments) {
    $null = $object.GetType().InvokeMember($name, 'SetProperty', $null, $object, (Get-Bare $arguments))
}
function Open-Msi([string]$path, [int]$mode) {
    Invoke-Com $installer 'OpenDatabase' @($path, $mode)
}
function Close-Com($object) {
    if ($null -ne $object) { $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($object) }
}
# The first column of the first row of a query, or $null.
function Read-Value($database, [string]$query) {
    $view = Invoke-Com $database 'OpenView' @($query)
    try {
        $null = Invoke-Com $view 'Execute'
        $record = Invoke-Com $view 'Fetch'
        if ($null -eq $record) { return $null }
        return Get-Com $record 'StringData' @(1)
    } finally {
        $null = Invoke-Com $view 'Close'
        Close-Com $view
    }
}
function Read-Property($database, [string]$name) {
    Read-Value $database "SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = '$name'"
}
# Every text the installer's windows show, as "dialog/control=text" lines.
function Read-Texts($database) {
    $view = Invoke-Com $database 'OpenView' @('SELECT `Dialog_`, `Control`, `Text` FROM `Control`')
    $texts = @{}
    try {
        $null = Invoke-Com $view 'Execute'
        while ($true) {
            $record = Invoke-Com $view 'Fetch'
            if ($null -eq $record) { break }
            $key = (Get-Com $record 'StringData' @(1)) + '/' + (Get-Com $record 'StringData' @(2))
            $texts[$key] = Get-Com $record 'StringData' @(3)
        }
    } finally {
        $null = Invoke-Com $view 'Close'
        Close-Com $view
    }
    $texts
}

$Base = (Resolve-Path $Base).Path
$Language = (Resolve-Path $Language).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("msi-language-" + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory $work
$languageCopy = Join-Path $work 'language.msi'
$transform = Join-Path $work 'language.mst'
$check = Join-Path $work 'check.msi'

try {
    # 1. The language MSI's copy takes the base's product code.
    Copy-Item $Language $languageCopy
    $baseDb = Open-Msi $Base 0
    $productCode = Read-Property $baseDb 'ProductCode'
    $baseLanguage = Read-Property $baseDb 'ProductLanguage'
    $baseTexts = Read-Texts $baseDb
    Close-Com $baseDb

    $languageDb = Open-Msi $languageCopy 1
    $languageId = Read-Property $languageDb 'ProductLanguage'
    if (-not ($languageId -match '^\d+$')) { throw "No ProductLanguage in $Language" }
    if ($languageId -eq $baseLanguage) { throw "Both MSIs have the language $languageId" }
    $view = Invoke-Com $languageDb 'OpenView' @("UPDATE ``Property`` SET ``Value`` = '$productCode' WHERE ``Property`` = 'ProductCode'")
    $null = Invoke-Com $view 'Execute'
    $null = Invoke-Com $view 'Close'
    Close-Com $view
    $null = Invoke-Com $languageDb 'Commit'

    # 2. The transform from the base to the language MSI.
    $baseDb = Open-Msi $Base 0
    $differs = Invoke-Com $languageDb 'GenerateTransform' @($baseDb, $transform)
    if (-not $differs) { throw 'The two MSIs have the same tables: nothing to embed' }
    # No error conditions to ignore, no validation: the transform only ever
    # meets the MSI it is stored in.
    $null = Invoke-Com $languageDb 'CreateTransformSummaryInfo' @($baseDb, $transform, 0, 0)
    $languageTexts = Read-Texts $languageDb
    Close-Com $languageDb
    Close-Com $baseDb
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()

    # 3. Into the base MSI, as the storage named by the language ID.
    $baseDb = Open-Msi $Base 1
    $view = Invoke-Com $baseDb 'OpenView' @('SELECT `Name`, `Data` FROM `_Storages`')
    $null = Invoke-Com $view 'Execute'
    $record = Invoke-Com $installer 'CreateRecord' @(2)
    Set-Com $record 'StringData' @(1, $languageId)
    $null = Invoke-Com $record 'SetStream' @(2, $transform)
    $null = Invoke-Com $view 'Modify' @(3, $record)   # 3: insert or replace
    $null = Invoke-Com $view 'Close'
    Close-Com $record
    Close-Com $view
    $null = Invoke-Com $baseDb 'Commit'
    Close-Com $baseDb
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()

    # 4. The package lists the language: "x64;1033" becomes "x64;1033,1031".
    $baseDb = Open-Msi $Base 1
    $summary = Get-Com $baseDb 'SummaryInformation' @(1)
    $template = [string](Get-Com $summary 'Property' @(7))
    $parts = $template.Split(';')
    if ($parts.Count -ne 2) { throw "Unexpected package template: $template" }
    $languages = @($parts[1].Split(',') | Where-Object { $_ -ne '' })
    if ($languages -notcontains $languageId) { $languages += $languageId }
    $newTemplate = $parts[0] + ';' + ($languages -join ',')
    Set-Com $summary 'Property' @(7, $newTemplate)
    $null = Invoke-Com $summary 'Persist'
    Close-Com $summary
    $null = Invoke-Com $baseDb 'Commit'
    Close-Com $baseDb
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()

    # 5. Check what a German Windows does: take the stored transform out of
    # the finished MSI and apply it.
    Copy-Item $Base $check
    $checkDb = Open-Msi $check 1
    $summary = Get-Com $checkDb 'SummaryInformation' @(0)
    $stored = [string](Get-Com $summary 'Property' @(7))
    Close-Com $summary
    if ($stored -ne $newTemplate) { throw "The package template is '$stored', not '$newTemplate'" }
    $name = Read-Value $checkDb "SELECT ``Name`` FROM ``_Storages`` WHERE ``Name`` = '$languageId'"
    if ($name -ne $languageId) { throw "The MSI has no storage $languageId" }
    # ":1031" names the transform stored in the MSI itself.
    $null = Invoke-Com $checkDb 'ApplyTransform' @(":$languageId", 0)
    $appliedLanguage = Read-Property $checkDb 'ProductLanguage'
    if ($appliedLanguage -ne $languageId) { throw "With the transform the language is $appliedLanguage, not $languageId" }
    $appliedCode = Read-Property $checkDb 'ProductCode'
    if ($appliedCode -ne $productCode) { throw 'The transform changes the product code' }
    $appliedTexts = Read-Texts $checkDb
    Close-Com $checkDb
    $changed = 0
    foreach ($key in $languageTexts.Keys) {
        if ($appliedTexts[$key] -ne $languageTexts[$key]) { throw "The text of $key isn't the language MSI's" }
        if ($baseTexts[$key] -ne $languageTexts[$key]) { $changed++ }
    }
    if ($changed -lt 10) { throw "Only $changed texts differ between the languages" }

    Write-Host "Embedded language $languageId into $Base ($newTemplate, $changed texts differ)"
} finally {
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
