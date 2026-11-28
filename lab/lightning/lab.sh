#!/bin/bash
# The nosblox regtest Lightning lab on macOS: the
# shell form of the PowerShell scripts in this folder, with the same steps and
# the same rules (docs/design/verification-and-tips.md 3.15, ADR 0013).
#
#   ./lab.sh setup [--renew]          lab folder, certificate, test keys
#   ./lab.sh up [--pull]              containers, channel, provider
#   ./lab.sh status                   what is running
#   ./lab.sh pay [--show] [INVOICE]   pay an invoice (default: the newest open one)
#   ./lab.sh check [--sats N] [--wait S]
#   ./lab.sh run-app                  the lab build of the app (refused on macOS)
#   ./lab.sh down                     stop; nothing is deleted
#   ./lab.sh reset [--yes] [--app-data]
#
# Regtest only. It never downloads on its own: `up` stops when the pinned
# images are missing, and `up --pull` needs Emma's approval first (AGENTS.md,
# gate 1). It never touches the system trust store or /etc/hosts and needs no
# root. Written for the bash 3.2 that ships with macOS.

set -u
set -o pipefail

# ---- The fixed contract of the lab ------------------------------------------

LAB_HOST='pay.nosblox-lab.test'
LAB_ADDRESS='tips@pay.nosblox-lab.test'
# 443 on Windows (the .ps1 scripts). macOS lets a program that is not root
# listen below 1024 only on the wildcard address, and the provider listens on
# loopback alone, so the lab uses 8443 here (zap_lab::LAB_HTTPS_PORT).
LAB_HTTPS_PORT=8443
LAB_RELAY_PORT=7447
LAB_PROJECT='nosblox-lab'
HERE="$(cd "$(dirname "$0")" && pwd -P)"
LAB_COMPOSE_FILE="$HERE/docker-compose.yml"
LAB_REPO_ROOT="$(cd "$HERE/../.." && pwd -P)"
LAB_BITCOIND='nosblox-lab-bitcoind'
LAB_RECIPIENT='nosblox-lab-lnd-recipient'
LAB_PAYER='nosblox-lab-lnd-payer'
# Regtest only. The same pair is in docker-compose.yml; it guards nothing.
LAB_RPC_USER='lab'
LAB_RPC_PASSWORD='nosblox-lab-regtest'
LAB_WALLET='lab'
LAB_CERT_FILES='ca.der provider.cert.der provider.key.der'
CHANNEL_SAT=1000000
FUNDING_BTC='1'

fail() {
    echo "FAILED: $*"
    exit 1
}

# The lab folder: NOSBLOX_LAB_DIR when set (absolute), else
# ~/Library/Application Support/nosblox-lab on macOS, else ~/.local/share/nosblox-lab.
lab_dir() {
    local dir="${NOSBLOX_LAB_DIR:-}"
    if [ -n "$dir" ]; then
        case "$dir" in
        /*) ;;
        *) echo "FAILED: NOSBLOX_LAB_DIR must be an absolute path: $dir" >&2; return 1 ;;
        esac
        echo "${dir%/}"
        return
    fi
    [ -n "${HOME:-}" ] || { echo 'FAILED: HOME is not set, and NOSBLOX_LAB_DIR is not set either.' >&2; return 1; }
    if [ "$(uname -s)" = Darwin ]; then
        echo "$HOME/Library/Application Support/nosblox-lab"
    else
        echo "${XDG_DATA_HOME:-$HOME/.local/share}/nosblox-lab"
    fi
}

# JSON from stdin, one value by a dotted path ("a.b.0.c"); empty when absent.
json_get() {
    python3 -I -c '
import json, sys
try:
    value = json.load(sys.stdin)
except Exception:
    sys.exit(0)
for key in sys.argv[1].split(".") if sys.argv[1] else []:
    if isinstance(value, list) and key.isdigit() and int(key) < len(value):
        value = value[int(key)]
    elif isinstance(value, dict) and key in value:
        value = value[key]
    else:
        sys.exit(0)
if value is None:
    sys.exit(0)
if isinstance(value, bool):
    print("true" if value else "false")
elif isinstance(value, (dict, list)):
    print(json.dumps(value))
else:
    print(value)
' "$1"
}

# A whole number, or 0. lncli prints 64-bit numbers as strings.
to_int() {
    case "${1:-}" in
    '' | *[!0-9]*) echo 0 ;;
    *) echo "$1" ;;
    esac
}

# A command-line number from $2 for option $1, from $3 to $4; anything else fails
# (the message goes to stderr, since callers read stdout).
int_arg() {
    case "${2:-}" in
    '' | *[!0-9]* | 0?*) fail "$1 needs a whole number from $3 to $4." >&2 ;;
    esac
    [ "${#2}" -le 7 ] && [ "$2" -ge "$3" ] && [ "$2" -le "$4" ] || fail "$1 must be from $3 to $4." >&2
    echo "$2"
}

# Ends process $1 and every process below it (cargo runs the test as its child).
kill_tree() {
    local child
    for child in $(pgrep -P "$1" 2>/dev/null); do kill_tree "$child"; done
    kill "$1" 2>/dev/null
}

port_open() {
    nc -z -G 1 127.0.0.1 "$1" >/dev/null 2>&1
}

# ---- Docker -----------------------------------------------------------------

assert_docker() {
    command -v docker >/dev/null 2>&1 || fail 'docker was not found. Install a Docker runtime (on the Mac: colima) and start it.'
    docker info --format '{{.ServerVersion}}' >/dev/null 2>&1 ||
        fail 'Docker is not running. Start it (on the Mac: colima start) and try again. Set DOCKER_CONFIG if your Docker CLI config needs it.'
}

compose() {
    docker compose -p "$LAB_PROJECT" -f "$LAB_COMPOSE_FILE" "$@"
}

missing_images() {
    local image
    compose config --images | sort -u | while read -r image; do
        [ -n "$image" ] || continue
        docker image inspect --format '{{.Id}}' "$image" >/dev/null 2>&1 || echo "$image"
    done
}

bitcoin_cli() {
    docker exec --user bitcoin "$LAB_BITCOIND" bitcoin-cli -regtest \
        "-rpcuser=$LAB_RPC_USER" "-rpcpassword=$LAB_RPC_PASSWORD" "$@"
}

bitcoin_wallet() {
    bitcoin_cli "-rpcwallet=$LAB_WALLET" "$@"
}

lncli() {
    local container="$1"
    shift
    docker exec "$container" lncli --network=regtest "$@"
}

# lncli output as JSON text, or nothing when the call failed.
lncli_json() {
    lncli "$@" 2>/dev/null || true
}

block_height() {
    local height
    height="$(bitcoin_cli getblockcount 2>/dev/null | tr -d '[:space:]')"
    case "$height" in
    '' | *[!0-9]*) echo -1 ;;
    *) echo "$height" ;;
    esac
}

add_blocks() {
    local address
    address="$(bitcoin_wallet getnewaddress | tr -d '[:space:]')" || fail 'bitcoind gave no address.'
    bitcoin_wallet generatetoaddress "$1" "$address" >/dev/null || fail 'bitcoind could not mine.'
}

# Waits until an LND node reports synced_to_chain. LND calls itself synced
# only while the newest block is less than 2 hours old, so a lab that sat idle
# needs one new block: it is mined on a timer, whether or not the node answers.
wait_lnd_synced() {
    local container="$1" seconds="${2:-180}" first="${3:-8}"
    local start now next
    start=$(date +%s)
    next=$((start + first))
    while :; do
        now=$(date +%s)
        [ $((now - start)) -lt "$seconds" ] || return 1
        if [ "$(lncli_json "$container" getinfo | json_get synced_to_chain)" = true ]; then
            return 0
        fi
        if [ "$now" -ge "$next" ]; then
            add_blocks 1
            next=$((now + 15))
        fi
        sleep 1
    done
}

wait_until() {
    local seconds="$1" what="$2"
    shift 2
    local start
    start=$(date +%s)
    until "$@"; do
        [ $(($(date +%s) - start)) -lt "$seconds" ] || fail "Timed out after $seconds s waiting for $what."
        sleep 1
    done
}

# ---- The provider -----------------------------------------------------------

provider_cargo() {
    (cd "$LAB_REPO_ROOT" && cargo run --quiet -p nosblox-social --example lab-provider --offline --locked -- "$@")
}

# The provider's pid when it is running and really ours: the pid in
# run/provider.pid (written by the provider once it listens) must belong to a
# process whose program is named lab-provider.
provider_pid() {
    local lab="$1" pid name
    [ -f "$lab/run/provider.pid" ] || return 1
    pid="$(tr -d '[:space:]' <"$lab/run/provider.pid")"
    case "$pid" in '' | *[!0-9]*) return 1 ;; esac
    name="$(ps -p "$pid" -o comm= 2>/dev/null)" || return 1
    [ "$(basename "$name")" = lab-provider ] || return 1
    echo "$pid"
}

stop_provider() {
    local lab="$1" pid stopped=1 i
    if pid="$(provider_pid "$lab")"; then
        kill -TERM "$pid" 2>/dev/null
        for i in 1 2 3 4 5 6 7 8 9 10; do
            kill -0 "$pid" 2>/dev/null || break
            sleep 1
        done
        kill -0 "$pid" 2>/dev/null && kill -KILL "$pid" 2>/dev/null
        stopped=0
    fi
    rm -f "$lab/run/provider.pid"
    return $stopped
}

start_provider() {
    local lab="$1" log start
    provider_pid "$lab" >/dev/null && return 1
    port_open "$LAB_HTTPS_PORT" && fail "Another program already listens on 127.0.0.1:$LAB_HTTPS_PORT. The lab provider needs that port."
    port_open "$LAB_RELAY_PORT" && fail "Another program already listens on 127.0.0.1:$LAB_RELAY_PORT. The lab relay needs that port."
    mkdir -p "$lab/logs" "$lab/run"
    rm -f "$lab/run/provider.pid"
    log="$lab/logs/provider.log"
    # Built here first, so a compile error is shown and not hidden.
    (cd "$LAB_REPO_ROOT" && cargo build --quiet -p nosblox-social --example lab-provider --offline --locked) ||
        fail 'The provider did not build.'
    # exec, so no shell is left holding this script's output; every stream of
    # the provider goes to its log.
    (cd "$LAB_REPO_ROOT" && exec nohup cargo run --quiet -p nosblox-social --example lab-provider --offline --locked -- \
        serve --dir "$lab" --container "$LAB_RECIPIENT" --relay-port "$LAB_RELAY_PORT") >>"$log" 2>&1 </dev/null &
    disown $! 2>/dev/null
    start=$(date +%s)
    while [ $(($(date +%s) - start)) -lt 90 ]; do
        if provider_pid "$lab" >/dev/null && port_open "$LAB_HTTPS_PORT" && port_open "$LAB_RELAY_PORT"; then
            return 0
        fi
        sleep 0.3
    done
    stop_provider "$lab"
    fail "The provider did not start. Last log lines: $(tail -n 5 "$log" 2>/dev/null | tr '\n' '|')"
}

# ---- setup --------------------------------------------------------------------

# The setup step's scratch folder: its keys are wiped, then it is removed.
SETUP_WORK=''
cleanup_setup_work() {
    local f
    [ -n "$SETUP_WORK" ] && [ -d "$SETUP_WORK" ] || return 0
    find "$SETUP_WORK" -type f -name '*.key.*' 2>/dev/null | while read -r f; do remove_secret "$f"; done
    rm -rf "$SETUP_WORK"
}

# Overwrites a file with zeros, then deletes it.
remove_secret() {
    local size
    [ -f "$1" ] || return 0
    size=$(wc -c <"$1" | tr -d ' ')
    [ "$size" -gt 0 ] && dd if=/dev/zero of="$1" bs="$size" count=1 conv=notrunc 2>/dev/null
    rm -f "$1"
}

# True when the three DER files in $1 are a CA, a leaf it signed for the lab
# host that stays valid for 30 more days, and the leaf's private key.
certs_valid() {
    local dir="$1" work="$2" name from_cert from_key month=2592000
    for name in $LAB_CERT_FILES; do [ -f "$dir/$name" ] || return 1; done
    openssl x509 -inform DER -in "$dir/ca.der" -out "$work/check-ca.pem" 2>/dev/null || return 1
    openssl x509 -inform DER -in "$dir/provider.cert.der" -out "$work/check-leaf.pem" 2>/dev/null || return 1
    openssl x509 -in "$work/check-ca.pem" -noout -checkend $month >/dev/null 2>&1 || return 1
    openssl x509 -in "$work/check-leaf.pem" -noout -checkend $month >/dev/null 2>&1 || return 1
    openssl verify -x509_strict -purpose sslserver -verify_hostname "$LAB_HOST" \
        -CAfile "$work/check-ca.pem" "$work/check-leaf.pem" >/dev/null 2>&1 || return 1
    from_cert="$(openssl x509 -in "$work/check-leaf.pem" -noout -pubkey 2>/dev/null)" || return 1
    from_key="$(openssl pkey -inform DER -in "$dir/provider.key.der" -pubout 2>/dev/null)" || return 1
    [ -n "$from_cert" ] && [ "$from_cert" = "$from_key" ]
}

make_certs() {
    local dir="$1" work="$2" serial first name
    cat >"$work/ca.cnf" <<EOF
[req]
prompt = no
distinguished_name = dn
x509_extensions = v3_ca
[dn]
CN = nosblox lab CA (regtest, this PC only)
[v3_ca]
basicConstraints = critical,CA:TRUE,pathlen:0
keyUsage = critical,keyCertSign
nameConstraints = critical,permitted;DNS:$LAB_HOST
subjectKeyIdentifier = hash
EOF
    cat >"$work/leaf.cnf" <<EOF
[req]
prompt = no
distinguished_name = dn
[dn]
CN = $LAB_HOST
[v3_leaf]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = DNS:$LAB_HOST
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
EOF
    serial="$(openssl rand -hex 16)"
    first=$(printf '%02x' $((0x${serial:0:2} & 0x7f)))
    serial="0x$first${serial:2}"
    local curve='-algorithm EC -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve'
    # shellcheck disable=SC2086
    if ! {
        openssl genpkey $curve -out "$work/ca.key.pem" 2>/dev/null &&
            openssl req -new -x509 -config "$work/ca.cnf" -extensions v3_ca -key "$work/ca.key.pem" \
                -sha256 -days 3650 -out "$work/ca.pem" 2>/dev/null &&
            openssl genpkey $curve -out "$work/leaf.key.pem" 2>/dev/null &&
            openssl req -new -config "$work/leaf.cnf" -key "$work/leaf.key.pem" -sha256 \
                -out "$work/leaf.csr" 2>/dev/null &&
            openssl x509 -req -in "$work/leaf.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key.pem" \
                -set_serial "$serial" -days 3650 -sha256 -extfile "$work/leaf.cnf" -extensions v3_leaf \
                -out "$work/leaf.pem" 2>/dev/null
    }; then
        remove_secret "$work/ca.key.pem"
        fail 'openssl could not make the certificates. Nothing was changed.'
    fi
    # The CA key is needed for one signature. Nothing can be signed with this
    # CA after this line.
    remove_secret "$work/ca.key.pem"
    mkdir -p "$work/made"
    openssl x509 -in "$work/ca.pem" -outform DER -out "$work/made/ca.der" &&
        openssl x509 -in "$work/leaf.pem" -outform DER -out "$work/made/provider.cert.der" &&
        openssl pkcs8 -topk8 -nocrypt -in "$work/leaf.key.pem" -outform DER -out "$work/made/provider.key.der" ||
        fail 'openssl could not write the certificates. Nothing was changed.'
    remove_secret "$work/leaf.key.pem"
    certs_valid "$work/made" "$work" || fail 'The new certificates did not pass their own check. Nothing was changed.'
    for name in $LAB_CERT_FILES; do cp -f "$work/made/$name" "$dir/$name"; done
    chmod 600 "$dir/provider.key.der"
    remove_secret "$work/made/provider.key.der"
}

cmd_setup() {
    local renew=0 lab work out npub
    while [ $# -gt 0 ]; do
        case "$1" in --renew) renew=1 ;; *) fail "unknown option: $1" ;; esac
        shift
    done
    command -v openssl >/dev/null 2>&1 || fail 'openssl was not found.'
    lab="$(lab_dir)" || exit 1
    mkdir -p "$lab" "$lab/app-data" "$lab/logs" "$lab/run"
    chmod 700 "$lab"
    echo "Lab folder  : $lab"
    work="$lab/run/setup-$$"
    mkdir -p "$work"
    SETUP_WORK="$work"
    trap cleanup_setup_work EXIT
    if [ $renew -eq 0 ] && certs_valid "$lab" "$work"; then
        echo 'Certificates: kept (valid)'
    else
        provider_pid "$lab" >/dev/null && fail 'The provider is running with the current certificate. Run lab.sh down first.'
        make_certs "$lab" "$work"
        echo "Certificates: made (CA and $LAB_HOST, 3650 days; the CA key is deleted)"
    fi
    echo 'Test keys   : checking (the first build of the provider takes a few minutes)'
    out="$(provider_cargo init --dir "$lab")" || fail 'lab-provider init failed.'
    npub="$(printf '%s\n' "$out" | sed -n 's/^recipient_npub=//p')"
    printf '%s\n' "$out" | grep -q '^provider_pubkey=' || fail 'lab-provider init did not print provider_pubkey.'
    [ -n "$npub" ] || fail 'lab-provider init did not print recipient_npub.'
    echo "Test keys   : $(printf '%s\n' "$out" | sed -n 's/^keys=//p') (keys.json)"
    echo "Test account: $npub"
    echo "Address     : $LAB_ADDRESS"
}

# ---- up -----------------------------------------------------------------------

active_channel() {
    lncli_json "$LAB_PAYER" listchannels | python3 -I -c '
import json, sys
try:
    data = json.load(sys.stdin)
except Exception:
    sys.exit(1)
for channel in data.get("channels") or []:
    if channel.get("remote_pubkey") == sys.argv[1] and channel.get("active") is True:
        sys.exit(0)
sys.exit(1)
' "$1"
}

bitcoind_answers() { bitcoin_cli getblockchaininfo >/dev/null 2>&1; }

payer_funded() {
    [ "$(to_int "$(lncli_json "$LAB_PAYER" walletbalance | json_get confirmed_balance)")" -ge $((CHANNEL_SAT * 2)) ]
}

cmd_up() {
    local pull=0 lab name ready=1 missing height key channels pending has_channel has_pending address peer start next
    while [ $# -gt 0 ]; do
        case "$1" in --pull) pull=1 ;; *) fail "unknown option: $1" ;; esac
        shift
    done
    lab="$(lab_dir)" || exit 1

    # 1. Lab folder, certificate and keys.
    for name in $LAB_CERT_FILES keys.json; do [ -f "$lab/$name" ] || ready=0; done
    if [ $ready -eq 0 ]; then
        "$HERE/lab.sh" setup || fail 'setup failed.'
    fi

    # 2. Containers.
    assert_docker
    missing="$(missing_images)"
    if [ -n "$missing" ]; then
        if [ $pull -eq 0 ]; then
            echo 'These Docker images are not on this computer:'
            printf '  %s\n' $missing
            echo 'Downloading them needs approval first (AGENTS.md, gate 1). Then run: lab.sh up --pull'
            exit 2
        fi
        echo 'Containers  : downloading the images'
        compose pull || fail 'docker compose pull failed.'
    fi
    echo 'Containers  : starting'
    compose up -d --pull never 2>&1 | sed 's/^/  /' || fail 'docker compose up failed.'

    # 3. Chain: a wallet and 101 blocks, so the first block reward can be spent.
    wait_until 120 bitcoind bitcoind_answers
    if ! bitcoin_cli listwallets | grep -q "\"$LAB_WALLET\""; then
        bitcoin_cli loadwallet "$LAB_WALLET" >/dev/null 2>&1 ||
            bitcoin_cli -named createwallet "wallet_name=$LAB_WALLET" load_on_startup=true >/dev/null ||
            fail 'The lab wallet could not be made.'
    fi
    height="$(block_height)"
    [ "$height" -lt 101 ] && add_blocks $((101 - height))
    echo "Chain       : height $(block_height)"

    # 4. Both LND nodes follow the chain.
    wait_lnd_synced "$LAB_RECIPIENT" || fail "Timed out waiting for $LAB_RECIPIENT to sync to the chain."
    wait_lnd_synced "$LAB_PAYER" || fail "Timed out waiting for $LAB_PAYER to sync to the chain."
    key="$(lncli_json "$LAB_RECIPIENT" getinfo | json_get identity_pubkey)"
    [ -n "$key" ] || fail 'The recipient node did not report its public key.'

    # 5. Coins for the payer node, when it has none.
    channels="$(lncli_json "$LAB_PAYER" listchannels)"
    pending="$(lncli_json "$LAB_PAYER" pendingchannels)"
    [ -n "$channels" ] && [ -n "$pending" ] || fail 'The payer node did not list its channels.'
    has_channel="$(printf '%s' "$channels" | json_get channels.0.chan_id)"
    has_pending="$(printf '%s' "$pending" | json_get pending_open_channels.0.channel.channel_point)"
    if [ -z "$has_channel" ] && [ -z "$has_pending" ]; then
        if ! payer_funded; then
            if [ "$(to_int "$(lncli_json "$LAB_PAYER" walletbalance | json_get unconfirmed_balance)")" -eq 0 ]; then
                address="$(lncli_json "$LAB_PAYER" newaddress p2wkh | json_get address)"
                case "$address" in bcrt1*) ;; *) fail 'The payer node gave no regtest address.' ;; esac
                bitcoin_wallet sendtoaddress "$address" "$FUNDING_BTC" >/dev/null || fail 'The payer node could not be funded.'
                echo "Payer       : sent $FUNDING_BTC regtest BTC"
            fi
            add_blocks 1
            wait_until 90 'the payer node to see its coins' payer_funded
            wait_lnd_synced "$LAB_PAYER" || fail "Timed out waiting for $LAB_PAYER to sync to the chain."
        fi

        # 6. The channel: all of it on the payer's side, so it can pay.
        lncli "$LAB_PAYER" connect "$key@$LAB_RECIPIENT:9735" >/dev/null 2>&1
        lncli "$LAB_PAYER" openchannel --node_key "$key" --local_amt "$CHANNEL_SAT" --push_amt 0 >/dev/null ||
            fail 'The channel could not be opened.'
        echo "Channel     : opening, $CHANNEL_SAT sat"
        has_pending=yes
    fi
    if ! active_channel "$key"; then
        [ -n "$has_pending" ] && add_blocks 6
        peer="$key@$LAB_RECIPIENT:9735"
        start=$(date +%s)
        next=$start
        until active_channel "$key"; do
            [ $(($(date +%s) - start)) -lt 120 ] || fail 'Timed out waiting for the channel to become active.'
            if [ "$(date +%s)" -ge "$next" ]; then
                # After a restart the two nodes may not have found each other yet.
                lncli "$LAB_PAYER" connect "$peer" >/dev/null 2>&1
                next=$(($(date +%s) + 10))
            fi
            sleep 1
        done
    fi
    echo 'Channel     : active'

    # 7. The provider.
    if start_provider "$lab"; then echo 'Provider    : started'; else echo 'Provider    : already running'; fi
    echo
    cmd_status
}

# ---- status -------------------------------------------------------------------

line() { printf '%-12s: %s\n' "$1" "$2"; }

cmd_status() {
    local lab docker_up=0 states name state parts='' nodes_up=0 height channels pending first active cap balances='' node sat pid https relay ready
    lab="$(lab_dir)" || exit 1
    line 'Lab folder' "$lab"
    if command -v docker >/dev/null 2>&1 && docker info --format '{{.ServerVersion}}' >/dev/null 2>&1; then
        docker_up=1
    else
        line Containers 'Docker is not running (on the Mac: colima start).'
    fi
    if [ $docker_up -eq 1 ]; then
        states="$(docker ps -a --filter name=nosblox-lab- --format '{{.Names}}={{.State}}' 2>/dev/null)"
        nodes_up=1
        for name in "$LAB_BITCOIND" "$LAB_RECIPIENT" "$LAB_PAYER"; do
            state="$(printf '%s\n' "$states" | sed -n "s/^$name=//p")"
            [ -n "$state" ] || state='not created'
            [ "$state" = running ] || nodes_up=0
            parts="$parts${parts:+, }${name#nosblox-lab-} $state"
        done
        line Containers "$parts"
    fi
    if [ $nodes_up -eq 1 ]; then
        height="$(block_height)"
        if [ "$height" -ge 0 ]; then line Chain "regtest, height $height"; else line Chain 'bitcoind does not answer yet'; fi
        channels="$(lncli_json "$LAB_PAYER" listchannels)"
        pending="$(lncli_json "$LAB_PAYER" pendingchannels)"
        first="$(printf '%s' "$channels" | json_get channels.0.chan_id)"
        if [ -z "$channels" ]; then
            line Channel 'the payer node does not answer yet'
        elif [ -n "$first" ]; then
            active='not active'
            [ "$(printf '%s' "$channels" | json_get channels.0.active)" = true ] && active=active
            cap="$(to_int "$(printf '%s' "$channels" | json_get channels.0.capacity)")"
            line Channel "$active, capacity $cap sat (payer -> recipient)"
        elif [ -n "$(printf '%s' "$pending" | json_get pending_open_channels.0.channel.channel_point)" ]; then
            line Channel 'opening (waiting for blocks)'
        else
            line Channel none
        fi
        for node in "payer:$LAB_PAYER" "recipient:$LAB_RECIPIENT"; do
            sat="$(lncli_json "${node#*:}" channelbalance | json_get local_balance.sat)"
            if [ -z "$sat" ]; then sat=unknown; else sat="$(to_int "$sat") sat"; fi
            balances="$balances${balances:+, }${node%%:*} $sat"
        done
        line Balances "$balances (spendable in the channel)"
    elif [ $docker_up -eq 1 ]; then
        line Chain 'not running (start the lab with lab.sh up)'
        line Channel unknown
        line Balances unknown
    fi
    https=closed
    relay=closed
    port_open "$LAB_HTTPS_PORT" && https=open
    port_open "$LAB_RELAY_PORT" && relay=open
    state=down
    if pid="$(provider_pid "$lab")"; then
        if [ $https = open ] && [ $relay = open ]; then state="up (pid $pid)"; else state="starting or stuck (pid $pid)"; fi
    fi
    line Provider "$state; https 127.0.0.1:$LAB_HTTPS_PORT $https, relay ws://127.0.0.1:$LAB_RELAY_PORT $relay"
    ready="$(grep -E '^[0-9]+ READY ' "$lab/logs/provider.log" 2>/dev/null | tail -n 1 | tr ' ' '\n' | sed -n 's/^recipient=//p')"
    if [ -n "$ready" ]; then line 'Test account' "$ready"; else line 'Test account' 'not known yet (run lab.sh setup or up to see it)'; fi
    line Address "$LAB_ADDRESS"
}

# ---- pay ----------------------------------------------------------------------

assert_regtest_invoice() {
    case "$1" in lnbcrt*) ;; *) fail 'Refused: that is not a regtest invoice (it does not start with lnbcrt).' ;; esac
    case "$1" in *[!a-z0-9]*) fail 'Refused: that is not an invoice.' ;; esac
    [ ${#1} -le 4096 ] || fail 'Refused: that is not an invoice.'
}

cmd_pay() {
    local show=0 text='' listed decoded msat hash paid status reason rc
    while [ $# -gt 0 ]; do
        case "$1" in
        --show) show=1 ;;
        -*) fail "unknown option: $1" ;;
        *) text="$1" ;;
        esac
        shift
    done
    text="$(printf '%s' "$text" | tr -d '[:space:]' | tr '[:upper:]' '[:lower:]')"
    text="${text#lightning:}"
    [ -n "$text" ] && assert_regtest_invoice "$text"
    assert_docker
    if [ $show -eq 0 ]; then
        { wait_lnd_synced "$LAB_PAYER" 60 2 && wait_lnd_synced "$LAB_RECIPIENT" 60 2; } ||
            fail 'The lab nodes do not answer. Is the lab up? (lab.sh up)'
    fi
    if [ -z "$text" ]; then
        listed="$(lncli_json "$LAB_RECIPIENT" listinvoices --pending_only)"
        [ -n "$listed" ] || fail 'The recipient node does not answer. Is the lab up? (lab.sh up)'
        text="$(printf '%s' "$listed" | python3 -I -c '
import json, sys, time
def num(value):
    try:
        return int(value)
    except Exception:
        return 0
now = int(time.time())
open_ = []
for item in json.load(sys.stdin).get("invoices") or []:
    request = str(item.get("payment_request") or "").lower()
    if (item.get("state") or "OPEN") == "OPEN" and request and num(item.get("creation_date")) + num(item.get("expiry")) > now:
        open_.append((num(item.get("creation_date")), num(item.get("add_index")), request))
if open_:
    open_.sort()
    print(len(open_), open_[-1][2])
')"
        [ -n "$text" ] || fail 'No unpaid invoice was found. Ask for one in the app first.'
        echo "Open invoices on the recipient node: ${text%% *}. Taking the newest."
        text="${text#* }"
        assert_regtest_invoice "$text"
    fi
    decoded="$(lncli_json "$LAB_PAYER" decodepayreq "$text")"
    [ -n "$decoded" ] || fail 'The payer node could not read that invoice (or does not answer). Nothing was paid.'
    msat="$(to_int "$(printf '%s' "$decoded" | json_get num_msat)")"
    hash="$(printf '%s' "$decoded" | json_get description_hash)"
    [ -n "$hash" ] || hash="(none; description: $(printf '%s' "$decoded" | json_get description))"
    echo "Invoice     : ${text:0:24}...${text: -8}"
    echo "Amount      : $msat msat ($((msat / 1000)) sat)"
    echo "Desc. hash  : $hash"
    echo "Payment hash: $(printf '%s' "$decoded" | json_get payment_hash)"
    if [ $show -eq 1 ]; then
        echo 'Result      : NOT PAID (--show only prints)'
        return 0
    fi
    echo 'Paying from the payer node...'
    # With --json lncli prints the final payment on stdout, also when it failed.
    rc=0
    paid="$(lncli "$LAB_PAYER" payinvoice --force --json --timeout 30s "$text" 2>/dev/null)" || rc=$?
    paid="$(printf '%s' "$paid" | python3 -I -c '
import json, sys
text = sys.stdin.read()
start = text.find("{")
try:
    print(json.dumps(json.loads(text[start:]))) if start >= 0 else None
except Exception:
    pass
')"
    status="$(printf '%s' "$paid" | json_get status)"
    if [ $rc -eq 0 ] && [ "$status" = SUCCEEDED ]; then
        echo "Result      : PAID, $(to_int "$(printf '%s' "$paid" | json_get value_msat)") msat, fee $(to_int "$(printf '%s' "$paid" | json_get fee_msat)") msat"
        return 0
    fi
    reason="$(printf '%s' "$paid" | json_get failure_reason)"
    echo "Result      : NOT PAID (${status:-FAILED}, lncli exit $rc) $reason"
    exit 1
}

# ---- check --------------------------------------------------------------------

cmd_check() {
    local sats=0 wait=60 lab out err pid shown=0 paid=0 deadline count line invoice code
    while [ $# -gt 0 ]; do
        case "$1" in
        --sats) sats="$(int_arg --sats "${2:-}" 0 1000000)" || exit 1; shift ;;
        --wait) wait="$(int_arg --wait "${2:-}" 5 600)" || exit 1; shift ;;
        *) fail "unknown option: $1" ;;
        esac
        shift
    done
    [ "$sats" -le 1000000 ] || fail '--sats must be from 0 to 1000000.'
    [ "$wait" -ge 5 ] && [ "$wait" -le 600 ] || fail '--wait must be from 5 to 600 seconds.'
    lab="$(lab_dir)" || exit 1
    [ -f "$lab/ca.der" ] || fail 'The lab certificate is missing. Run lab.sh up first.'
    { port_open "$LAB_HTTPS_PORT" && port_open "$LAB_RELAY_PORT"; } || fail 'The lab provider is not running. Run lab.sh up first.'
    echo 'Check       : building (the first time takes a few minutes)'
    (cd "$LAB_REPO_ROOT" && cargo test -p nosblox-social --example lab-provider --features zap-lab --offline --locked --no-run --quiet) ||
        fail 'The check did not build.'
    mkdir -p "$lab/logs"
    out="$lab/logs/check.log"
    err="$lab/logs/check.err.log"
    rm -f "$out" "$err"
    if [ "$sats" -gt 0 ]; then export NOSBLOX_LAB_CHECK_SATS="$sats"; else export NOSBLOX_LAB_CHECK_SATS=''; fi
    export NOSBLOX_LAB_DIR="$lab" NOSBLOX_LAB_CHECK_WAIT="$wait"
    (cd "$LAB_REPO_ROOT" && exec cargo test -p nosblox-social --example lab-provider --features zap-lab --offline --locked \
        --quiet -- --ignored --exact tests::live_lab_check --nocapture) >"$out" 2>"$err" </dev/null &
    pid=$!
    # shellcheck disable=SC2064
    trap "kill_tree $pid" EXIT
    deadline=$(($(date +%s) + wait + 120))
    while :; do
        count=$(wc -l <"$out" 2>/dev/null | tr -d ' ')
        while [ "$shown" -lt "${count:-0}" ]; do
            shown=$((shown + 1))
            line="$(sed -n "${shown}p" "$out")"
            case "$line" in
            'invoice ok: lnbcrt'*)
                echo 'Check       : invoice ok (regtest, amount and description hash match)'
                invoice="${line#invoice ok: }"
                if [ $paid -eq 0 ]; then
                    paid=1
                    "$HERE/lab.sh" pay "$invoice" || fail 'The payer node could not pay the invoice.'
                fi
                ;;
            'pay request ok'* | 'receipt ok'*) echo "Check       : $line" ;;
            esac
        done
        if ! kill -0 "$pid" 2>/dev/null; then
            count=$(wc -l <"$out" 2>/dev/null | tr -d ' ')
            [ "$shown" -ge "${count:-0}" ] && break
            continue
        fi
        [ "$(date +%s)" -lt "$deadline" ] || fail 'The check did not finish in time.'
        sleep 0.5
    done
    wait "$pid"
    code=$?
    trap - EXIT
    if [ $code -ne 0 ]; then
        fail "The check failed. $(grep -hE '^(pay request|invoice): |no valid receipt|^error' "$out" "$err" 2>/dev/null | tr '\n' ' ') See $err"
    fi
    if [ "$sats" -gt 0 ]; then
        echo 'Check       : PASSED (pay request, invoice, payment, receipt)'
    else
        echo 'Check       : PASSED (pay request only; add --sats 21 for the whole flow)'
    fi
}

# ---- run-app, down, reset -----------------------------------------------------

cmd_run_app() {
    local lab desktop steam
    # A lab build of the app keeps its identity's wrapping key in the same
    # login-keychain item as the real app (service nosblox, account
    # identity-wrap-v1), so on macOS it could replace the real one.
    if [ "$(uname -s)" = Darwin ]; then
        fail 'Refused on macOS: a lab build of the app would share the real app'"'"'s login-keychain item (service nosblox, account identity-wrap-v1). Use lab.sh check for the whole exchange without the window.'
    fi
    lab="$(lab_dir)" || exit 1
    [ -d "$lab" ] || fail "The lab folder is missing: $lab. Run lab.sh setup (or up) first."
    [ -f "$lab/ca.der" ] || fail "The lab certificate is missing: $lab/ca.der. Run lab.sh setup (or up) first."
    desktop="$LAB_REPO_ROOT/apps/desktop"
    [ -f "$desktop/package.json" ] || fail "The desktop app was not found: $desktop"
    command -v npm >/dev/null 2>&1 || fail 'npm was not found. Install Node.js.'
    mkdir -p "$lab/app-data" "$lab/steam-empty"
    [ -z "$(ls -A "$lab/steam-empty")" ] || fail "Refused: $lab/steam-empty is not empty. It must stay empty; remove what is in it."
    { port_open "$LAB_HTTPS_PORT" && port_open "$LAB_RELAY_PORT"; } || echo 'Note: the lab provider is not running. Start it with lab.sh up.'
    echo "Lab app     : data in $lab/app-data"
    NOSBLOX_DATA_DIR="$lab/app-data" \
        NOSBLOX_ZAP_LAB_DIR="$lab" \
        NOSBLOX_SOCIAL_ALLOW_LOOPBACK=1 \
        NOSBLOX_SOCIAL_RELAYS="ws://127.0.0.1:$LAB_RELAY_PORT" \
        NOSBLOX_STEAM_ROOT="$lab/steam-empty" \
        CARGO_NET_OFFLINE=true \
        npm --prefix "$desktop" run tauri -- dev --features zap-lab
}

cmd_down() {
    local lab
    lab="$(lab_dir)" || exit 1
    if stop_provider "$lab"; then echo 'Provider    : stopped'; else echo 'Provider    : was not running'; fi
    assert_docker
    compose stop 2>&1 | sed 's/^/  /' || fail 'docker compose stop failed. The containers may still run.'
    echo 'Containers  : stopped (volumes kept)'
}

cmd_reset() {
    local yes=0 app_data=0 lab names targets='' name entry known records item is_known
    while [ $# -gt 0 ]; do
        case "$1" in --yes) yes=1 ;; --app-data) app_data=1 ;; *) fail "unknown option: $1" ;; esac
        shift
    done
    lab="$(lab_dir)" || exit 1
    names="run logs steam-empty $LAB_CERT_FILES"
    [ $app_data -eq 1 ] && names="$names app-data keys.json"
    for name in $names; do [ -e "$lab/$name" ] && targets="$targets $name"; done
    known=" run logs app-data steam-empty keys.json $LAB_CERT_FILES "
    if [ -d "$lab" ]; then
        for entry in "$lab"/* "$lab"/.[!.]* "$lab"/..?*; do
            [ -e "$entry" ] || [ -L "$entry" ] || continue
            name="$(basename "$entry")"
            is_known=0
            for item in $known; do [ "$name" = "$item" ] && is_known=1; done
            [ $is_known -eq 1 ] || fail "Refused: $lab does not look like a lab folder (it holds '$name')."
        done
    fi
    for records in ledgers transactions; do
        if [ -d "$lab/app-data/$records" ] && [ -n "$(find "$lab/app-data/$records" -type f 2>/dev/null | head -n 1)" ]; then
            fail "Refused: a real deployment was made from the lab app (files in $lab/app-data/$records). Uninstall it first, in the lab app (lab.sh run-app). Nothing was changed."
        fi
    done
    if [ -d "$lab/steam-empty" ] && [ -n "$(ls -A "$lab/steam-empty")" ]; then
        fail "Refused: $lab/steam-empty is not empty. It must hold nothing. Nothing was changed."
    fi
    if [ $yes -eq 0 ]; then
        echo 'Nothing was removed. With --yes this would remove:'
        echo "  the containers and volumes of the compose project $LAB_PROJECT (chain, wallets, channel)"
        for name in $targets; do echo "  $lab/$name"; done
        [ $app_data -eq 1 ] || echo "Kept unless --app-data is given: $lab/app-data and $lab/keys.json"
        return 0
    fi
    stop_provider "$lab" && echo 'Provider    : stopped'
    assert_docker
    compose down -v --remove-orphans 2>&1 | sed 's/^/  /' ||
        fail 'docker compose down failed. Nothing in the lab folder was removed; run lab.sh reset --yes again.'
    echo 'Containers  : removed, with their volumes'
    for name in $targets; do
        case "$name" in keys.json | provider.key.der) remove_secret "$lab/$name" ;; *) rm -rf "${lab:?}/$name" ;; esac
        echo "Removed     : $lab/$name"
    done
    if [ -d "$lab" ] && [ -z "$(ls -A "$lab")" ]; then
        rmdir "$lab"
        echo "Removed     : $lab (it was empty)"
    fi
}

# ---- main ---------------------------------------------------------------------

command="${1:-}"
[ $# -gt 0 ] && shift
case "$command" in
setup) cmd_setup "$@" ;;
up) cmd_up "$@" ;;
status) cmd_status ;;
pay) cmd_pay "$@" ;;
check) cmd_check "$@" ;;
run-app) cmd_run_app ;;
down) cmd_down ;;
reset) cmd_reset "$@" ;;
*)
    sed -n '6,13p' "$HERE/lab.sh" | sed 's/^# \{0,1\}//'
    [ -z "$command" ] || exit 2
    ;;
esac
