//! What PowerShell has, for completing `.ps1` scripts: its commands, asked of PowerShell in the
//! background the first time they are needed, and each command's parameters, asked the first
//! time one is typed. Until an answer comes, and where PowerShell isn't installed, it knows the
//! common commands of its own.

use std::{
    collections::{HashMap, HashSet},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use ttr_core::taskfile;

/// A command PowerShell has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsCommand {
    pub name: String,
    /// `Cmdlet`, `Function` or `Alias`.
    pub kind: String,
    /// The module it is from.
    pub module: String,
    /// What an alias stands for.
    pub alias_of: String,
}

impl PsCommand {
    /// What completion shows next to it.
    pub fn detail(&self) -> String {
        match (self.kind.as_str(), self.module.as_str()) {
            ("Alias", _) => format!("alias of {}", self.alias_of),
            (kind, "") => kind.to_lowercase(),
            (kind, module) => format!("{} · {module}", kind.to_lowercase()),
        }
    }
}

/// The parameters every cmdlet has.
pub const COMMON: &[&str] = &[
    "Verbose",
    "Debug",
    "ErrorAction",
    "WarningAction",
    "InformationAction",
    "ProgressAction",
    "ErrorVariable",
    "WarningVariable",
    "InformationVariable",
    "OutVariable",
    "OutBuffer",
    "PipelineVariable",
];

/// The words PowerShell's language has.
pub const KEYWORDS: &[&str] = &[
    "if", "elseif", "else", "foreach", "for", "while", "do", "until", "switch", "function",
    "filter", "param", "begin", "process", "end", "try", "catch", "finally", "throw", "return",
    "break", "continue", "exit", "trap",
];

/// Common commands and their parameters, known without asking.
const BUILT_IN: &[(&str, &str)] = &[
    ("Get-ChildItem", "Path Filter Include Exclude Recurse Depth Force Name File Directory Hidden"),
    ("Set-Location", "Path LiteralPath PassThru StackName"),
    ("Get-Location", "PSProvider PSDrive Stack StackName"),
    ("Push-Location", "Path LiteralPath PassThru StackName"),
    ("Pop-Location", "PassThru StackName"),
    ("Get-Content", "Path LiteralPath TotalCount Tail Wait Raw Encoding Delimiter"),
    ("Set-Content", "Path LiteralPath Value Encoding NoNewline Force PassThru"),
    ("Add-Content", "Path LiteralPath Value Encoding NoNewline Force PassThru"),
    (
        "Out-File",
        "FilePath LiteralPath Encoding Append Force NoClobber NoNewline Width InputObject",
    ),
    ("New-Item", "Path Name ItemType Value Force"),
    ("Remove-Item", "Path LiteralPath Filter Include Exclude Recurse Force"),
    ("Copy-Item", "Path LiteralPath Destination Container Recurse Force Filter Include Exclude"),
    ("Move-Item", "Path LiteralPath Destination Force Filter Include Exclude PassThru"),
    ("Rename-Item", "Path LiteralPath NewName Force PassThru"),
    ("Get-Item", "Path LiteralPath Filter Include Exclude Force"),
    ("Test-Path", "Path LiteralPath PathType IsValid Filter Include Exclude"),
    ("Join-Path", "Path ChildPath AdditionalChildPath Resolve"),
    ("Split-Path", "Path Parent Leaf LeafBase Extension Qualifier NoQualifier IsAbsolute"),
    ("Resolve-Path", "Path LiteralPath Relative RelativeBasePath"),
    ("Write-Host", "Object NoNewline Separator ForegroundColor BackgroundColor"),
    ("Write-Output", "InputObject NoEnumerate"),
    ("Write-Error", "Message Exception ErrorRecord Category ErrorId TargetObject"),
    ("Write-Warning", "Message"),
    ("Write-Verbose", "Message"),
    ("Start-Process", "FilePath ArgumentList WorkingDirectory Wait NoNewWindow PassThru Verb"),
    ("Start-Sleep", "Seconds Milliseconds Duration"),
    ("Get-Process", "Name Id IncludeUserName Module FileVersionInfo"),
    ("Stop-Process", "Name Id InputObject Force PassThru"),
    ("Wait-Process", "Name Id InputObject Timeout"),
    ("Invoke-WebRequest", "Uri Method Headers Body ContentType OutFile UseBasicParsing TimeoutSec"),
    ("Invoke-RestMethod", "Uri Method Headers Body ContentType OutFile TimeoutSec"),
    ("Invoke-Expression", "Command"),
    ("Select-Object", "Property ExcludeProperty ExpandProperty First Last Skip Unique Index"),
    ("Where-Object", "FilterScript Property Value EQ NE GT LT Like Match Contains"),
    ("ForEach-Object", "Process Begin End MemberName Parallel ThrottleLimit"),
    ("Sort-Object", "Property Descending Unique Top Bottom"),
    ("Group-Object", "Property NoElement AsHashTable"),
    ("Measure-Object", "Property Sum Average Maximum Minimum Line Word Character"),
    ("Select-String", "Pattern Path LiteralPath SimpleMatch CaseSensitive NotMatch Context Quiet"),
    ("Tee-Object", "FilePath Variable Append"),
    ("Get-Date", "Date Format UFormat AsUTC"),
    ("Get-Command", "Name Module CommandType Syntax"),
    ("Get-Help", "Name Full Examples Detailed Parameter Online"),
    ("Import-Module", "Name Force Global PassThru Prefix"),
    ("Get-Variable", "Name ValueOnly Scope"),
    ("Set-Variable", "Name Value Scope Option PassThru"),
    ("ConvertTo-Json", "InputObject Depth Compress AsArray"),
    ("ConvertFrom-Json", "InputObject AsHashtable Depth"),
    ("Format-Table", "Property AutoSize Wrap GroupBy HideTableHeaders"),
    ("Format-List", "Property GroupBy"),
    ("Out-String", "InputObject Width Stream"),
    ("Out-Null", "InputObject"),
    ("Start-Job", "ScriptBlock FilePath Name ArgumentList WorkingDirectory"),
    ("Receive-Job", "Job Name Id Wait Keep AutoRemoveJob"),
    ("Wait-Job", "Job Name Id Timeout Any"),
    ("Expand-Archive", "Path LiteralPath DestinationPath Force PassThru"),
    ("Compress-Archive", "Path LiteralPath DestinationPath CompressionLevel Update Force"),
    ("Clear-Host", ""),
];

/// Aliases PowerShell has on every platform.
const ALIASES: &[(&str, &str)] = &[
    ("cd", "Set-Location"),
    ("dir", "Get-ChildItem"),
    ("gci", "Get-ChildItem"),
    ("gc", "Get-Content"),
    ("echo", "Write-Output"),
    ("del", "Remove-Item"),
    ("ni", "New-Item"),
    ("iwr", "Invoke-WebRequest"),
    ("irm", "Invoke-RestMethod"),
    ("iex", "Invoke-Expression"),
    ("select", "Select-Object"),
    ("where", "Where-Object"),
    ("?", "Where-Object"),
    ("foreach", "ForEach-Object"),
    ("%", "ForEach-Object"),
    ("cls", "Clear-Host"),
    ("pwd", "Get-Location"),
    ("pushd", "Push-Location"),
    ("popd", "Pop-Location"),
];

/// Lists the commands: a line for each, `name`, kind, module and what an alias stands for, by
/// tabs.
const LIST: &str = "$ErrorActionPreference = 'SilentlyContinue'\n\
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
    foreach ($c in Get-Command -CommandType Alias,Function,Cmdlet) {\n\
    $of = if ($c.CommandType -eq 'Alias') { $c.Definition } else { '' }\n\
    [Console]::Out.WriteLine(\"$($c.Name)`t$($c.CommandType)`t$($c.Source)`t$of\")\n\
    }\n";

#[derive(Debug, Default)]
struct Known {
    commands: Vec<PsCommand>,
    /// By the command's name in lower case.
    parameters: HashMap<String, Vec<String>>,
    /// Commands whose parameters were asked for, in lower case.
    asked: HashSet<String>,
    listed: bool,
    /// Something came since [`Catalog::changed`] was last asked.
    changed: bool,
}

/// What PowerShell has. Cheap to clone: the clones share what is known.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// The program and its arguments, as `powershell` in the settings; empty asks nothing.
    program: Vec<String>,
    known: Arc<Mutex<Known>>,
}

impl Catalog {
    pub fn new(program: Vec<String>) -> Self {
        let mut known = Known::default();
        for (name, parameters) in BUILT_IN {
            known.commands.push(PsCommand {
                name: (*name).into(),
                kind: "Cmdlet".into(),
                module: String::new(),
                alias_of: String::new(),
            });
            let mut parameters: Vec<String> =
                parameters.split_whitespace().map(String::from).collect();
            parameters.extend(COMMON.iter().map(|p| (*p).to_owned()));
            known.parameters.insert(name.to_lowercase(), parameters);
        }
        for (alias, of) in ALIASES {
            known.commands.push(PsCommand {
                name: (*alias).into(),
                kind: "Alias".into(),
                module: String::new(),
                alias_of: (*of).into(),
            });
        }
        Self { program, known: Arc::new(Mutex::new(known)) }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The commands known; the first call asks PowerShell for all of them.
    pub fn commands(&self) -> Vec<PsCommand> {
        let mut known = self.known();
        if !known.listed && !self.program.is_empty() {
            known.listed = true;
            let this = self.clone();
            thread::spawn(move || {
                let Some(text) = this.ask(LIST) else {
                    return;
                };
                let listed: Vec<PsCommand> = text
                    .lines()
                    .filter_map(|line| {
                        let mut fields = line.split('\t');
                        let name = fields.next().filter(|n| !n.is_empty())?;
                        Some(PsCommand {
                            name: name.to_owned(),
                            kind: fields.next().unwrap_or_default().to_owned(),
                            module: fields.next().unwrap_or_default().to_owned(),
                            alias_of: fields.next().unwrap_or_default().trim().to_owned(),
                        })
                    })
                    .collect();
                if listed.is_empty() {
                    return;
                }
                let mut known = this.known();
                let mut commands = listed;
                for own in &known.commands {
                    if !commands.iter().any(|c| c.name.eq_ignore_ascii_case(&own.name)) {
                        commands.push(own.clone());
                    }
                }
                known.commands = commands;
                known.changed = true;
            });
        }
        known.commands.clone()
    }

    /// The command a name is: itself, or what it is an alias of.
    pub fn find(&self, name: &str) -> Option<PsCommand> {
        let known = self.known();
        let command = known.commands.iter().find(|c| c.name.eq_ignore_ascii_case(name))?;
        if command.kind != "Alias" {
            return Some(command.clone());
        }
        let of = &command.alias_of;
        Some(known.commands.iter().find(|c| c.name.eq_ignore_ascii_case(of)).cloned().unwrap_or(
            PsCommand {
                name: of.clone(),
                kind: "Cmdlet".into(),
                module: String::new(),
                alias_of: String::new(),
            },
        ))
    }

    /// The parameters of a command or alias, if known; asks PowerShell the first time.
    pub fn parameters(&self, name: &str) -> Option<Vec<String>> {
        let command = self.find(name)?;
        let key = command.name.to_lowercase();
        let mut known = self.known();
        if let Some(parameters) = known.parameters.get(&key) {
            return Some(parameters.clone());
        }
        if self.program.is_empty() || !known.asked.insert(key.clone()) {
            return None;
        }
        let this = self.clone();
        let quoted = command.name.replace('\'', "''");
        thread::spawn(move || {
            let script = format!(
                "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
                 (Get-Command -Name '{quoted}' -ErrorAction SilentlyContinue).Parameters.Keys"
            );
            let Some(text) = this.ask(&script) else {
                return;
            };
            let parameters: Vec<String> =
                text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            let mut known = this.known();
            known.parameters.insert(key, parameters);
            known.changed = true;
        });
        None
    }

    /// Whether an answer came since the last call.
    pub fn changed(&self) -> bool {
        std::mem::take(&mut self.known().changed)
    }

    /// What PowerShell prints for a script, if it runs.
    fn ask(&self, script: &str) -> Option<String> {
        let (program, args) = self.program.split_first()?;
        let out = Command::new(program)
            .args(args)
            .arg("-EncodedCommand")
            .arg(taskfile::encoded(script))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

impl Default for Catalog {
    /// Only what it knows of its own: asks nothing.
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_common_commands_without_powershell() {
        let catalog = Catalog::default();
        assert!(catalog.commands().iter().any(|c| c.name == "Get-ChildItem"));
        assert_eq!(catalog.find("GCI").unwrap().name, "Get-ChildItem");
        let parameters = catalog.parameters("gci").unwrap();
        assert!(parameters.contains(&"Recurse".to_owned()));
        assert!(parameters.contains(&"ErrorAction".to_owned()));
        assert_eq!(catalog.parameters("npm"), None);
        assert!(!catalog.changed());
        assert_eq!(catalog.find("cd").unwrap().detail(), "cmdlet");
        assert_eq!(catalog.commands()[0].detail(), "cmdlet");
    }
}
