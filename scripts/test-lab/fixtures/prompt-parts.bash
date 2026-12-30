# Source this in an interactive Bash session. Each printf below is a separate PTY write.
prompt_fixture_dir=${BASH_SOURCE[0]%/*}
prompt_fixture_mode=
prompt_fixture_render() {
    PS1='user@split:/fixture$ '
    case $prompt_fixture_mode in
        gate|early|fast|brief|slow)
            local first=${EPOCHREALTIME/./}
            printf 'user@sp'
            if [[ $prompt_fixture_mode == brief ]]; then
                # Avoid fork/exec latency obscuring a four-millisecond write interval.
                while (( ${EPOCHREALTIME/./} - first < 4000 )); do :; done
            elif [[ $prompt_fixture_mode == slow ]]; then
                sleep .12
            elif [[ $prompt_fixture_mode != fast ]]; then
                while [[ ! -e $prompt_fixture_dir/release ]]; do sleep .01; done
            fi
            if [[ $prompt_fixture_mode == brief || $prompt_fixture_mode == slow ]]; then
                printf '%d' "$(( ${EPOCHREALTIME/./} - first ))" > "$prompt_fixture_dir/write-interval"
            fi
            PS1='lit:/fixture$ '
            ;;
    esac
    prompt_fixture_mode=
}
PROMPT_COMMAND=prompt_fixture_render
