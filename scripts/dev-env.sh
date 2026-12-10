# Point ALG at the repository-local cache for development. Source it:
#   . scripts/dev-env.sh
ALG_CACHE_DIR="$(cd "$(dirname "${BASH_SOURCE:-$0}")/.." && pwd)/.cache"
export ALG_CACHE_DIR
echo "ALG_CACHE_DIR=$ALG_CACHE_DIR"
