{{- define "sluice-relay.name" -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "sluice-relay.labels" -}}
app.kubernetes.io/name: sluice-relay
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
{{- end -}}

{{- define "sluice-relay.selector" -}}
app.kubernetes.io/name: sluice-relay
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}
