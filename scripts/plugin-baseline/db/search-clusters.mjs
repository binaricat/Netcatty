// V1 has no OpenSearch picker. Exercise both supported V1 clients against
// OpenSearch, and keep the server names explicit in each compatibility lane.
export const searchClients = {
  hbase: 'hbase',
  dynamodb: 'dynamodb',
  milvus: 'milvus',
  solr: 'solr',
  chromadb: 'chromadb',
  elasticsearch: 'elasticsearch',
  easysearch: 'easysearch',
  opensearch: 'elasticsearch',
  'easysearch-opensearch': 'easysearch',
};

const ready = '/_cluster/health?wait_for_status=yellow&timeout=1s';
export const searchClusters = {
  hbase: [
    'eclipse-temurin:11-jre@sha256:018cce17ccb96115bcdaa2d6d463d776a9342801825f5e60fe55d8adbed3eb95',
    8080,
    '',
    '',
    '/',
  ],
  dynamodb: [
    'amazon/dynamodb-local:2.6.1@sha256:1856c05cc66a0e49dc1099e483ad2851477eeebe2135250ac11a1d1227db54b1',
    8000,
    '',
    '',
    '/',
  ],
  milvus: [
    'milvusdb/milvus:v2.5.6@sha256:fe39aa0fa006be4825a177b6b41393465deece910351c33a58170444265c63d8',
    19530,
    '',
    '',
  ],
  solr: [
    'solr:9.8.1-slim@sha256:99469bc1cfee49297d0e943c6255e7b20c9b8cdafb489d203eff9fded1987978',
    8983,
    '',
    '',
    '/solr/admin/info/system?wt=json',
  ],
  chromadb: [
    'chromadb/chroma:0.6.3@sha256:e0e78dc7609a599b63c99753442c7d01b1d3d369ce0e3bf3e0540536fec4fa7a',
    8000,
    '',
    '',
    '/api/v2/version',
  ],
  elasticsearch: [
    'elasticsearch:8.17.2@sha256:f388389127fe71274ff82493748e26677b88ff599785875f088627e0ca0e4c28',
    9200,
    '',
    '',
    ready,
  ],
  easysearch: [
    'infinilabs/easysearch@sha256:271386a19215e27ad293a2b5431bd8782c70362851555394d5dd6fcb96731736',
    9200,
    '',
    '',
    ready,
  ],
  opensearch: [
    'opensearchproject/opensearch:2.19.1@sha256:72fe2fc84be8295906b8efca020b46c58ed45c8da60cd9b8b49e1991e38e89a4',
    9200,
    '',
    '',
    ready,
  ],
};

const opts = '-Xms512m -Xmx512m -XX:ActiveProcessorCount=2';
export const clusterEnvironment = {
  hbase: { HBASE_HEAPSIZE: '512m', HBASE_OPTS: '-XX:ActiveProcessorCount=2' },
  milvus: {
    ETCD_USE_EMBED: 'true',
    ETCD_DATA_DIR: '/var/lib/milvus/etcd',
    COMMON_STORAGETYPE: 'local',
    LOG_LEVEL: 'warn',
    GOMAXPROCS: '2',
  },
  chromadb: { ANONYMIZED_TELEMETRY: 'false' },
  solr: { SOLR_HEAP: '512m' },
  elasticsearch: {
    'discovery.type': 'single-node',
    'xpack.security.enabled': 'false',
    'xpack.security.enrollment.enabled': 'false',
    'xpack.ml.enabled': 'false',
    'ingest.geoip.downloader.enabled': 'false',
    ES_JAVA_OPTS: opts,
  },
  easysearch: { ES_JAVA_OPTS: opts },
  opensearch: {
    'discovery.type': 'single-node',
    DISABLE_INSTALL_DEMO_CONFIG: 'true',
    DISABLE_SECURITY_PLUGIN: 'true',
    OPENSEARCH_JAVA_OPTS: opts,
  },
};

// Solr CoreAdmin CREATE takes the directory of an existing schema. Supply
// one for each test name, leaving core creation and all documents to the test.
const solrCommand = [
  'sh',
  '-ec',
  `for core in baseline gpui_sample; do
    dir="/var/solr/data/$core"
    mkdir -p "$dir"
    cp -R /opt/solr/server/solr/configsets/_default/conf "$dir/"
    sed -i 's|</schema>|<field name="title" type="string" stored="true" multiValued="false" /></schema>|' "$dir/conf/managed-schema.xml"
  done
  exec solr-foreground`,
];

// Apache provides a release archive. Verify the exact official SHA-512
// before unpacking inside the disposable container. No host mounts.
const hbaseCommand = [
  'sh',
  '-ec',
  `cd /tmp
  curl -q -fsS --proto '=https' --max-filesize 322913840 --max-time 150 \
    -o hbase.tar.gz https://archive.apache.org/dist/hbase/2.5.11/hbase-2.5.11-bin.tar.gz
  echo 'bad94b693c2f3013f91fb50bf8678d48c749815a8ca335531e85c0b62bfc18d34df253a43b50aa66b7ed5c1ff379e8ea0213b4a6f21441f93dd83eb21dec473c  hbase.tar.gz' | sha512sum -c -
  tar -xzf hbase.tar.gz
  cd hbase-2.5.11
  bin/hbase master start >/tmp/master.log 2>&1 &
  pid=$!
  until grep -q 'Master has completed initialization' /tmp/master.log; do
    kill -0 "$pid"
    sleep 1
  done
  exec bin/hbase rest start`,
];

export const clusterCommands = {
  hbase: hbaseCommand,
  easysearch: ['easysearch', '-Esecurity.enabled=false', '-Esecurity.ssl.http.enabled=false'],
  solr: solrCommand,
  milvus: ['milvus', 'run', 'standalone'],
  dynamodb: ['-jar', 'DynamoDBLocal.jar', '-inMemory', '-sharedDb', '-disableTelemetry'],
};
