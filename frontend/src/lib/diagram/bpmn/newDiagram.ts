// What "New diagram" opens: one empty process with its plane, so the first
// element the operator places comes from the palette.

/** The id of the empty process, the canvas root of a new diagram. */
export const NEW_DIAGRAM_ROOT = "Process_1";

export const NEW_DIAGRAM_XML = `<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC" id="Definitions_1" targetNamespace="http://bpmn.io/schema/bpmn">
  <bpmn:process id="${NEW_DIAGRAM_ROOT}" isExecutable="false" />
  <bpmndi:BPMNDiagram id="BPMNDiagram_1">
    <bpmndi:BPMNPlane id="BPMNPlane_1" bpmnElement="${NEW_DIAGRAM_ROOT}" />
  </bpmndi:BPMNDiagram>
</bpmn:definitions>
`;
