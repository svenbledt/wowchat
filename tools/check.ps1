<#
.SYNOPSIS
  Every check that must pass before a commit is pushed, run in the current shell (no window).
  There is no hosted CI: GitHub Actions minutes are kept for other projects.
  Output goes to the console and to logs/check.log, whose last line is `EXIT <code>`.
.EXAMPLE
  pwsh tools/check.ps1            # fmt, clippy, tests, comment budget
  pwsh tools/check.ps1 -Docker    # same, plus the Docker image build
#>
param([switch] $Docker)

$steps = @(
    'cargo fmt --check',
    'cargo clippy --all-targets -- -D warnings',
    'cargo test',
    'node --test tools/comment_budget.test.mjs',
    'node tools/comment_budget.mjs'
)
if ($Docker) { $steps += 'docker build -t wowchat-check .', 'docker rmi wowchat-check' }

$root = Split-Path $PSScriptRoot -Parent
$log = Join-Path $root 'logs/check.log'
New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
Set-Content $log ''
Push-Location $root
$code = 0
try {
    foreach ($step in $steps) {
        "> $step" | Tee-Object -FilePath $log -Append
        pwsh -NoLogo -NoProfile -Command "$step 2>&1" | Tee-Object -FilePath $log -Append
        $code = $LASTEXITCODE
        if ($code -ne 0) { break }
    }
} finally {
    Pop-Location
}
"EXIT $code" | Tee-Object -FilePath $log -Append
exit $code
