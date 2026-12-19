# Lytra Term shell integration for PowerShell (5.1 and 7+).
#
# Lytra Term starts PowerShell with this script (-EncodedCommand), after the user's
# profile. It replaces the prompt with a Warp-style block header:
#
#     <blank line>
#     ~\Desktop\lytra-term git:(master)      <- header, tagged for Lytra Term
#     <command typed here>
#
# The header is wrapped in an OSC 8 hyperlink whose URI carries the result of
# the previous command, e.g. "lytra-term:block?s=1&d=117" (s: 0 ok / 1 failed,
# d: duration in ms). On the first character it ends in "&t=1": a resize can
# leave pieces of a header behind, and this tells where a whole one starts. The tag lives in the grid cells, so it scrolls and
# reflows with the text. The window title is set to the short path.

$global:__lytra_term = @{ LastId = -1 }

function global:__lytra_term_branch([string]$dir) {
    while ($dir) {
        $git = [IO.Path]::Combine($dir, '.git')
        if ([IO.Directory]::Exists($git)) { $head = [IO.Path]::Combine($git, 'HEAD'); break }
        if ([IO.File]::Exists($git)) {
            # Worktree or submodule: ".git" is a file "gitdir: <path>".
            $target = ([IO.File]::ReadAllText($git) -replace '^gitdir:\s*', '').Trim()
            $head = [IO.Path]::Combine([IO.Path]::Combine($dir, $target), 'HEAD')
            break
        }
        $dir = [IO.Path]::GetDirectoryName($dir)
    }
    if (-not $head -or -not [IO.File]::Exists($head)) { return $null }
    $ref = ([IO.File]::ReadAllText($head)).Trim()
    if ($ref.StartsWith('ref: refs/heads/')) { return $ref.Substring(16) }
    return $ref.Substring(0, [Math]::Min(7, $ref.Length))
}

function global:prompt {
    $ok = $?
    $e = [char]27
    $st = "$e\"
    $state = $global:__lytra_term

    $meta = 's=-'
    $last = Get-History -Count 1
    if ($last -and $last.Id -ne $state.LastId) {
        $state.LastId = $last.Id
        $ms = [long]($last.EndExecutionTime - $last.StartExecutionTime).TotalMilliseconds
        $meta = 's=' + $(if ($ok) { '0' } else { '1' }) + "&d=$ms"
    }

    $loc = $ExecutionContext.SessionState.Path.CurrentLocation
    $path = $loc.Path
    $git = ''
    if ($loc.Provider.Name -eq 'FileSystem') {
        $path = $loc.ProviderPath
        $branch = __lytra_term_branch $path
        if ($branch) { $git = " git:($branch)" }
    }
    $short = $path
    if ($HOME -and $path.StartsWith($HOME, [StringComparison]::OrdinalIgnoreCase)) {
        $short = '~' + $path.Substring($HOME.Length)
    }
    $Host.UI.RawUI.WindowTitle = $short

    # A blank line separates blocks, except at the top of the screen (first
    # prompt, after cls).
    $lead = "`n"
    if ($Host.UI.RawUI.CursorPosition.Y -eq 0) { $lead = '' }
    $header = "$short$git"
    $first, $rest = $header.Substring(0, 1), $header.Substring(1)
    $link = "$e]8;;lytra-term:block?$meta"
    "$lead$link&t=1$st$e[38;2;178;178;178m$first$link$st$rest$e[0m$e]8;;$st`n$e[0m"
}
