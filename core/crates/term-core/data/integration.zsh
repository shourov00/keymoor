rm -rf "$TC_DIR"; unset TC_DIR
if [[ -n "${TC_ZDOTDIR+x}" ]]; then export ZDOTDIR="$TC_ZDOTDIR"; unset TC_ZDOTDIR; else unset ZDOTDIR; fi
[[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]] && . "${ZDOTDIR:-$HOME}/.zshenv"
if [[ -o interactive ]]; then
  typeset -g __tc_running=
  __tc_precmd() {
    local code=$?
    [[ -n $__tc_running ]] && printf '\e]133;D;%s\a' $code
    __tc_running=
    local p=${PWD//\%/%25}; p=${p// /%20}
    printf '\e]7;file://%s%s\a' "$HOST" "$p"
    [[ $PS1 == *'133;A'* ]] || PS1=$'%{\e]133;A\a%}'"$PS1"$'%{\e]133;B\a%}'
  }
  __tc_preexec() {
    __tc_running=1
    printf '\e]133;C;cmdline=%s\a' "${1//[[:cntrl:]]/ }"
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook precmd __tc_precmd
  add-zsh-hook preexec __tc_preexec
fi
