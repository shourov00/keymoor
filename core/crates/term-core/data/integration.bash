rm -rf "$TC_DIR"; unset TC_DIR
[ -r /etc/profile ] && . /etc/profile
if [ -r ~/.bash_profile ]; then . ~/.bash_profile
elif [ -r ~/.bash_login ]; then . ~/.bash_login
elif [ -r ~/.profile ]; then . ~/.profile
elif [ -r ~/.bashrc ]; then . ~/.bashrc; fi
__tc_running=0
__tc_prompt() {
  local code=$?
  [ "$__tc_running" = 1 ] && printf '\e]133;D;%s\a' "$code"
  __tc_running=0
  local p=${PWD//%/%25}; p=${p// /%20}
  printf '\e]7;file://%s%s\a' "${HOSTNAME-}" "$p"
  case "$PS1" in *'133;A'*) ;; *) PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]' ;; esac
  return "$code"
}
__tc_run() {
  local c; c=$(HISTTIMEFORMAT= builtin history 1)
  [[ $c =~ ^\ *[0-9]+\*?\ *(.*) ]] && c=${BASH_REMATCH[1]}
  printf '\e]133;C;cmdline=%s\a' "${c//[[:cntrl:]]/ }"
}
PROMPT_COMMAND="__tc_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
# PS0 exists since bash 4.4. The arithmetic sets the flag in this shell and prints nothing.
__tc_none=
if [ "${BASH_VERSINFO[0]}${BASH_VERSINFO[1]}" -ge 44 ] 2>/dev/null; then
  PS0='$(__tc_run)${__tc_none:$((__tc_running=1, 0))}'"${PS0-}"
elif [ -z "$(trap -p DEBUG)" ]; then
  # Older ones, such as the bash of macOS: the trap runs before every command, but only the first one
  # after the prompt counts, and not those of the prompt or of completion.
  __tc_ready=0
  __tc_debug() {
    if [ "$__tc_ready" = 1 ] && [ -z "${COMP_LINE-}" ]; then
      __tc_ready=0
      if [ "$BASH_COMMAND" != __tc_prompt ]; then
        __tc_running=1
        __tc_run
      fi
    fi
    # Leaves $_ as it was.
    : "$1"
  }
  trap '__tc_debug "$_"' DEBUG
  PROMPT_COMMAND="$PROMPT_COMMAND
__tc_ready=1"
fi
