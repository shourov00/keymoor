rm -rf "$TC_DIR"; set -e TC_DIR
function __tc_prompt --on-event fish_prompt
    printf '\e]7;file://%s%s\a\e]133;A\a' $hostname (string escape --style=url -- $PWD)
end
function __tc_preexec --on-event fish_preexec
    printf '\e]133;C;cmdline=%s\a' (string replace -ra '[[:cntrl:]]' ' ' -- "$argv")
end
function __tc_postexec --on-event fish_postexec
    printf '\e]133;D;%s\a' $status
end
