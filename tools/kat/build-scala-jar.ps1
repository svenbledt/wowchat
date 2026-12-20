<#
.SYNOPSIS
  Builds the Scala bot from master into target/kat/wowchat.jar, the source of the known-answer vectors.
#>
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$tree = Join-Path (Split-Path $root -Parent) 'wowchat-scala-kat'
$out = Join-Path $root 'target\kat'
New-Item -ItemType Directory -Force $out | Out-Null

git -C $root worktree add --force --detach $tree master
try {
    docker build --target builder -t wowchat-scala-kat $tree
    if ($LASTEXITCODE -ne 0) { throw "docker build failed ($LASTEXITCODE)" }
    $id = docker create wowchat-scala-kat
    docker cp "${id}:/build/target/wowchat.jar" (Join-Path $out 'wowchat.jar')
    docker rm $id | Out-Null
    docker rmi wowchat-scala-kat | Out-Null
} finally {
    git -C $root worktree remove --force $tree
    # Windows marks git's folders read-only, which can leave both behind after `worktree remove`.
    Remove-Item $tree, (Join-Path $root '.git\worktrees\wowchat-scala-kat') -Recurse -Force -ErrorAction SilentlyContinue
    git -C $root worktree prune
}
Write-Output "jar: $(Join-Path $out 'wowchat.jar')"
