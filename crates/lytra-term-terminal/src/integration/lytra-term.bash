# Lytra Term shell integration for Bash (3.2 and later).
#
# Lytra Term starts Bash with this file as --rcfile. It loads the user's own
# files first and then replaces the prompt with the same block header as in
# PowerShell (see lytra-term.ps1):
#
#     <blank line>
#     ~/Desktop/lytra-term git:(main)      <- header, tagged for Lytra Term
#     <command typed here>
#
# The header is wrapped in an OSC 8 hyperlink whose URI carries the result of
# the previous command, e.g. "lytra-term:block?s=1&d=117" (s: 0 ok / 1 failed,
# d: duration in ms). On the first character it ends in "&t=1" (see
# lytra-term.ps1).
#
# Nothing here starts a process on each prompt: on Windows that is slow.

# --rcfile takes the place of the user's files: load what Bash would have.
# Lytra Term sets __lytra_term_login above for a login shell.
if [[ -n ${__lytra_term_login-} ]]; then
    # Some of these files go to the home folder; the tab chose another.
    __lytra_term_dir=$PWD
    [[ -r /etc/profile ]] && . /etc/profile
    if [[ -r ~/.bash_profile ]]; then
        . ~/.bash_profile
    elif [[ -r ~/.bash_login ]]; then
        . ~/.bash_login
    elif [[ -r ~/.profile ]]; then
        . ~/.profile
    fi
    cd -- "$__lytra_term_dir" 2>/dev/null
    unset __lytra_term_dir __lytra_term_login
elif [[ -r ~/.bashrc ]]; then
    . ~/.bashrc
fi

# Sets __lytra_term_time, in microseconds.
__lytra_term_now() {
    if [[ -n ${EPOCHREALTIME-} ]]; then
        # The decimal point is a comma in some languages.
        __lytra_term_time=${EPOCHREALTIME/[^0-9]/}
    else
        __lytra_term_time=$((SECONDS * 1000000))
    fi
}

# Sets __lytra_term_path to folder $1 as the system names it: Git Bash says
# /c/Users for C:/Users.
__lytra_term_native() {
    __lytra_term_path=$1
    [[ $OSTYPE == msys* || $OSTYPE == cygwin* ]] || return 0
    if [[ $1 =~ ^/([a-zA-Z])(/.*)?$ ]]; then
        __lytra_term_path="${BASH_REMATCH[1]^^}:${BASH_REMATCH[2]:-/}"
    else
        __lytra_term_path=$(cygpath -m -- "$1" 2>/dev/null) || __lytra_term_path=$1
    fi
}

# Sets __lytra_term_git to the branch of folder $1, or to nothing.
__lytra_term_branch() {
    local dir=$1 git='' ref=''
    __lytra_term_git=
    while :; do
        if [[ -d $dir/.git ]]; then
            git=$dir/.git
            break
        elif [[ -f $dir/.git ]]; then
            # Worktree or submodule: ".git" is a file "gitdir: <path>".
            IFS= read -r ref <"$dir/.git"
            git=${ref#gitdir: }
            [[ $git == /* || $git == [a-zA-Z]:* ]] || git=$dir/$git
            break
        fi
        [[ $dir == */* ]] || return 0
        dir=${dir%/*}
    done
    [[ -r $git/HEAD ]] || return 0
    IFS= read -r ref <"$git/HEAD"
    case $ref in
        'ref: refs/heads/'*) __lytra_term_git=${ref#ref: refs/heads/} ;;
        *) __lytra_term_git=${ref:0:7} ;;
    esac
}

__lytra_term_status() { return "$1"; }

__lytra_term_prompt() {
    local status=$? meta='s=-' ms command short home lead='\n'
    if [[ -n ${__lytra_term_start-} ]]; then
        __lytra_term_now
        ms=$(((__lytra_term_time - __lytra_term_start) / 1000))
        meta="s=$((status != 0))"
        # Without EPOCHREALTIME (Bash 4 and older) only seconds are known.
        [[ -n ${EPOCHREALTIME-} || $ms -gt 0 ]] && meta+="&d=$ms"
    fi

    # What the user's files wanted to run before each prompt.
    for command in ${__lytra_term_user[@]+"${__lytra_term_user[@]}"}; do
        __lytra_term_status "$status"
        eval "$command"
    done

    __lytra_term_native "$PWD"
    short=$__lytra_term_path
    if [[ $PWD == "$HOME" || $PWD == "$HOME"/* ]]; then
        # "~" is the home folder of the system for Lytra Term.
        __lytra_term_native "$HOME"
        home=${USERPROFILE-}
        if [[ -z $home || ${home//\\//} == "$__lytra_term_path" ]]; then
            short="~${PWD#"$HOME"}"
        fi
    fi
    __lytra_term_branch "$PWD"
    short+=${__lytra_term_git:+ git:($__lytra_term_git)}
    # The name of a folder must not be able to control the terminal.
    __lytra_term_header=${short//[[:cntrl:]]/?}
    __lytra_term_meta=$meta

    # A blank line separates blocks, except at the top of the screen.
    if [[ -n ${__lytra_term_top-} ]]; then
        lead=
        __lytra_term_top=
    fi
    shopt -s promptvars
    PS1=$lead'\[\e]0;${__lytra_term_header% git:(*}\a'
    PS1+='\e]8;;lytra-term:block?${__lytra_term_meta}&t=1\a\e[38;2;178;178;178m\]'
    PS1+='${__lytra_term_header:0:1}\[\e]8;;lytra-term:block?${__lytra_term_meta}\a\]'
    PS1+='${__lytra_term_header:1}\[\e[0m\e]8;;\a\]\n'
    # Last: what runs in here is not the user's command.
    __lytra_term_start=
    __lytra_term_status "$status"
}

# After these the prompt is at the top of the screen, like the first one.
__lytra_term_top=1
function clear { command clear "$@" && __lytra_term_top=1; }
function reset { command reset "$@" && __lytra_term_top=1; }

# When a command starts: PS0 is shown then (Bash 4.4 and later).
if ((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))); then
    if [[ -n ${EPOCHREALTIME-} ]]; then
        PS0='${PS1:$((__lytra_term_start=${EPOCHREALTIME/[^0-9]/},0)):0}'${PS0-}
    else
        PS0='${PS1:$((__lytra_term_start=SECONDS*1000000,0)):0}'${PS0-}
    fi
elif [[ -z $(trap -p DEBUG) ]]; then
    __lytra_term_debug() {
        [[ -n ${__lytra_term_start-} || $BASH_COMMAND == __lytra_term_prompt ]] && return 0
        __lytra_term_now
        __lytra_term_start=$__lytra_term_time
    }
    trap '__lytra_term_debug' DEBUG
fi

__lytra_term_user=(${PROMPT_COMMAND[@]+"${PROMPT_COMMAND[@]}"})
unset PROMPT_COMMAND
PROMPT_COMMAND=__lytra_term_prompt
__lytra_term_start=
