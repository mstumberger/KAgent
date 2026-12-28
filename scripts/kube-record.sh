#!/bin/sh
# Records the outputs of kubectl that the `kube` tool reads (docs/specs/kubernetes.md section 15), to replace the hand-written fixtures.
# THE OWNER runs it, against a THROWAWAY cluster made by kind or minikube. KAgent and its tests never run it. It only reads, it asks for no
# Secret, and it refuses a context whose name does not start with kind- or minikube. Look through the files before you hand them on.
#
#   scripts/kube-record.sh kind-kind [namespace]
set -eu

context=${1:-}
namespace=${2:-default}
case "$context" in
  kind-*|minikube*) ;;
  *) echo "usage: $0 <context> [namespace]; the context starts with kind- or minikube (a throwaway cluster)" >&2; exit 2 ;;
esac

out="$(dirname "$0")/../crates/kagentd/src/kube/testdata/recorded"
mkdir -p "$out"

# The exit code goes beside each output: what kubectl says with an error is recorded too.
record() {
  name=$1
  shift
  code=0
  kubectl "$@" "--context=$context" --request-timeout=15s >"$out/$name.out" 2>"$out/$name.err" || code=$?
  echo "$code" >"$out/$name.code"
  echo "$name: exit $code"
}

for kinds in pods deployments statefulsets daemonsets replicasets jobs cronjobs services ingresses configmaps persistentvolumeclaims horizontalpodautoscalers; do
  record "list-$kinds" get "$kinds" "--namespace=$namespace" --output=json
done
record list-nodes get nodes --output=json
record list-namespaces get namespaces --output=json
record events events "--namespace=$namespace" --output=json
record events-warnings events "--namespace=$namespace" --output=json --types=Warning
record top-pod top pod "--namespace=$namespace" --no-headers=true
record top-node top node --no-headers=true
record not-found get pod/kagent-no-such-pod "--namespace=$namespace" --output=json
record can-i-yes auth can-i get pods "--namespace=$namespace"

# The view of the kubeconfig: names and the KIND of sign-in only. The view itself can hold credentials, so it is not written down.
kubectl config view --output=jsonpath='{range .contexts[*]}{.name}{" user "}{.context.user}{"\n"}{end}' | awk -v context="$context" '$1 == context' >"$out/config-contexts.out"

deployment=$(kubectl get deployments "--namespace=$namespace" "--context=$context" --output=name | head -n 1)
if [ -n "$deployment" ]; then
  name=${deployment#*/}
  record rollout-status rollout status "deployment/$name" "--namespace=$namespace" --watch=false
  record rollout-history rollout history "deployment/$name" "--namespace=$namespace"
fi
pod=$(kubectl get pods "--namespace=$namespace" "--context=$context" --output=name | head -n 1)
if [ -n "$pod" ]; then
  record logs logs "${pod#*/}" "--namespace=$namespace" --tail=20 --limit-bytes=65536 --timestamps=true
fi
echo "written to $out"
