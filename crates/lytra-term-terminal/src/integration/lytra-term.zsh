# Lytra Term shell integration for Zsh (tested with 5.9, the one in macOS).
#
# Zsh looks for its files in $ZDOTDIR. Lytra Term points that at a folder of
# its own, where .zshenv, .zprofile and .zshrc all load this file, with their
# name in __lytra_term_step. Each step loads the user's own file; after the last one, the
# prompt is replaced with the same block header as in Bash (see
# lytra-term.bash for what it looks like and what its tags mean).
#
# Nothing here starts a process on each prompt.

# The value of ZDOTDIR the user has, and whether programs see it.
__lytra_term_keep_zdotdir() {
    typeset -g __lytra_term_zdotdir=${ZDOTDIR-} __lytra_term_zdotdir_type=${(t)ZDOTDIR-}
}

__lytra_term_restore_zdotdir() {
    unset ZDOTDIR
    case $__lytra_term_zdotdir_type in
        '') ;;
        *export*) typeset -gx ZDOTDIR=$__lytra_term_zdotdir ;;
        *) typeset -g ZDOTDIR=$__lytra_term_zdotdir ;;
    esac
}

# Sets __lytra_term_path to folder $1 as the system names it: on Windows,
# /c/Users is C:/Users.
__lytra_term_native() {
    emulate -L zsh
    typeset -g __lytra_term_path=$1
    [[ $OSTYPE == (msys|cygwin)* ]] || return 0
    if [[ $1 == /[a-zA-Z](|/*) ]]; then
        __lytra_term_path="${(U)1[2]}:${1[3,-1]:-/}"
    else
        __lytra_term_path=$(cygpath -m -- "$1" 2>/dev/null) || __lytra_term_path=$1
    fi
}

# Sets __lytra_term_git to the branch of folder $1, or to nothing.
__lytra_term_branch() {
    emulate -L zsh
    local dir=$1 git= ref=
    typeset -g __lytra_term_git=
    while true; do
        if [[ -d $dir/.git ]]; then
            git=$dir/.git
            break
        elif [[ -f $dir/.git ]]; then
            # Worktree or submodule: ".git" is a file "gitdir: <path>".
            IFS= read -r ref <"$dir/.git"
            git=${ref#gitdir: }
            [[ $git == (/|[a-zA-Z]:)* ]] || git=$dir/$git
            break
        fi
        [[ $dir == */* ]] || return 0
        dir=${dir%/*}
    done
    [[ -r $git/HEAD ]] || return 0
    IFS= read -r ref <"$git/HEAD"
    case $ref in
        'ref: refs/heads/'*) __lytra_term_git=${ref#ref: refs/heads/} ;;
        *) __lytra_term_git=${ref[1,7]} ;;
    esac
}

# When a command starts.
__lytra_term_preexec() {
    (( __lytra_term_start = EPOCHREALTIME ))
}

# Before the user's own hooks: they take time that is not the command's.
__lytra_term_finished() {
    local code=$?
    emulate -L zsh
    typeset -g __lytra_term_meta='s=-'
    if (( __lytra_term_start )); then
        integer ms=$(( (EPOCHREALTIME - __lytra_term_start) * 1000 ))
        __lytra_term_meta="s=$(( code != 0 ))&d=$ms"
    fi
    __lytra_term_start=0
}

# After the user's own hooks: themes set the prompt in theirs.
__lytra_term_precmd() {
    __lytra_term_prompt
    # Not in there: `emulate -L` takes the options back at the end.
    builtin setopt prompt_subst prompt_percent no_prompt_bang
}

__lytra_term_prompt() {
    emulate -L zsh
    local short home header lead=$'\n' link=$'%{\e]8;;lytra-term:block?${__lytra_term_meta}'
    __lytra_term_hook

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
    # The name of a folder must not be able to control the terminal.
    short=${short//[[:cntrl:]]/?}
    header="$short${__lytra_term_git:+ git:(${__lytra_term_git//[[:cntrl:]]/?})}"
    print -rn -- $'\e]0;'"$short"$'\a'
    # Zsh reads the prompt twice: first `$`, whose values are safe from then
    # on, and then `%`.
    typeset -g __lytra_term_first=${header[1]//\%/%%} __lytra_term_rest=${header[2,-1]//\%/%%}

    # A blank line separates blocks, except at the top of the screen.
    if [[ -n $__lytra_term_top ]]; then
        lead=
        __lytra_term_top=
    fi
    # "r=1": Zsh paints it all again when the width changes.
    PS1=$lead$link$'&t=1&r=1\a\e[38;2;178;178;178m%}${__lytra_term_first}'
    PS1+=$link$'\a%}${__lytra_term_rest}%{\e[0m\e]8;;\a%}\n'
    RPS1=
}

# Puts the hooks around those of the user, also the ones added later.
__lytra_term_hook() {
    emulate -L zsh
    if [[ ${precmd_functions[1]-} != __lytra_term_finished ||
        ${precmd_functions[-1]-} != __lytra_term_precmd ]]; then
        precmd_functions=(
            __lytra_term_finished
            ${precmd_functions:#__lytra_term_(finished|precmd)}
            __lytra_term_precmd
        )
    fi
}

case $__lytra_term_step in
    zshenv)
        typeset -g __lytra_term_files=$ZDOTDIR
        if (( ${+LYTRA_TERM_ZDOTDIR} )); then
            export ZDOTDIR=$LYTRA_TERM_ZDOTDIR
            unset LYTRA_TERM_ZDOTDIR
        else
            unset ZDOTDIR
        fi
        [[ -r ${ZDOTDIR-$HOME}/.zshenv ]] && . "${ZDOTDIR-$HOME}/.zshenv"
        ;;
    zprofile)
        __lytra_term_restore_zdotdir
        [[ -r ${ZDOTDIR-$HOME}/.zprofile ]] && . "${ZDOTDIR-$HOME}/.zprofile"
        ;;
    zshrc)
        # After these the prompt is at the top of the screen, like the first
        # one. Before the user's files, so theirs win if they have any.
        function clear { command clear "$@" && __lytra_term_top=1; }
        function reset { command reset "$@" && __lytra_term_top=1; }

        __lytra_term_restore_zdotdir
        # The Mac's /etc/zshrc has just put the history next to our files.
        if [[ ${HISTFILE-} == "$__lytra_term_files"/* ]]; then
            HISTFILE=${ZDOTDIR-$HOME}/${HISTFILE#"$__lytra_term_files"/}
        fi
        [[ -r ${ZDOTDIR-$HOME}/.zshrc ]] && . "${ZDOTDIR-$HOME}/.zshrc"

        zmodload zsh/datetime
        typeset -g __lytra_term_top=1
        typeset -gF __lytra_term_start=0
        preexec_functions+=(__lytra_term_preexec)
        __lytra_term_hook
        ;;
esac

# Zsh goes on to the next file: it has to be ours again. Programs started
# meanwhile must not see it.
if [[ $__lytra_term_step != zshrc && -o interactive ]]; then
    __lytra_term_keep_zdotdir
    unset ZDOTDIR
    typeset -g ZDOTDIR=$__lytra_term_files
fi
