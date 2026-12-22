// Positions are in CSS pixels. One GL context per surface, never per signal.
const vertex = `#version 300 es
layout(location=0) in vec2 a;
layout(location=1) in vec3 rgb;
layout(location=2) in vec2 b;
uniform vec2 size;
uniform float diameter;
out vec3 tint;
void main(){
  vec2 p=a;
  if(diameter==0.0){
    vec2 d=b-a;
    vec2 n=vec2(-d.y,d.x)/max(length(d),0.0001);
    p=(gl_VertexID<2?a:b)+n*((gl_VertexID%2==0)?-1.0:1.0);
  }
  gl_Position=vec4(p/size*vec2(2.,-2.)+vec2(-1.,1.),0.,1.);
  gl_PointSize=max(diameter,1.);
  tint=rgb;
}`;
const fragment = `#version 300 es
precision highp float;
in vec3 tint;
uniform float diameter;
out vec4 result;
void main(){
  result=vec4(tint,1.);
  if(diameter>0.){
    float r=length(gl_PointCoord-0.5);
    if(r>0.5) discard;
    if(r<0.17) result=vec4(1.);
  }
}`;

export function rgb(color: string) {
  const hex = color.startsWith("#") ? parseInt(color.slice(1), 16) : 0x0284c7;
  return [(hex >> 16) / 255, ((hex >> 8) & 255) / 255, (hex & 255) / 255];
}

export function liveRenderer(canvas: HTMLCanvasElement, dots: boolean) {
  const gl = canvas.getContext("webgl2", { depth: false, stencil: false, antialias: !dots });
  const ctx = gl ? null : canvas.getContext("2d");
  let program: WebGLProgram | null = null;
  let buffer: WebGLBuffer | null = null;
  let size: WebGLUniformLocation | null = null;
  let diameter: WebGLUniformLocation | null = null;
  let dpr = 1;
  function init() {
    if (!gl) return;
    program = gl.createProgram()!;
    for (const [type, source] of [
      [gl.VERTEX_SHADER, vertex],
      [gl.FRAGMENT_SHADER, fragment],
    ] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost())
      throw Error(gl.getProgramInfoLog(program) || "Ошибка WebGL 2");
    gl.useProgram(program);
    size = gl.getUniformLocation(program, "size");
    diameter = gl.getUniformLocation(program, "diameter");
    buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, dots ? 20 : 8, 0);
    gl.vertexAttribDivisor(0, dots ? 0 : 1);
    const attr = dots ? 1 : 2;
    gl.enableVertexAttribArray(attr);
    gl.vertexAttribPointer(attr, dots ? 3 : 2, gl.FLOAT, false, dots ? 20 : 8, 8);
    gl.vertexAttribDivisor(attr, dots ? 0 : 1);
  }
  init();
  const lost = (event: Event) => event.preventDefault();
  canvas.addEventListener("webglcontextlost", lost);
  canvas.addEventListener("webglcontextrestored", init);
  return {
    begin(w: number, h: number) {
      dpr = window.devicePixelRatio || 1;
      const width = Math.round(w * dpr),
        height = Math.round(h * dpr);
      if (canvas.width !== width) canvas.width = width;
      if (canvas.height !== height) canvas.height = height;
      if (gl) {
        gl.viewport(0, 0, width, height);
        gl.disable(gl.SCISSOR_TEST);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.uniform2f(size, w, h);
      } else if (ctx) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, w, h);
      }
    },
    points(data: Float32Array, count: number, width: number) {
      if (gl) {
        gl.uniform1f(diameter, width * dpr);
        gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW, 0, count * 5);
        gl.drawArrays(gl.POINTS, 0, count);
      } else if (ctx) {
        for (let i = 0; i < count * 5; i += 5) {
          ctx.fillStyle = `rgb(${data[i + 2] * 255},${data[i + 3] * 255},${data[i + 4] * 255})`;
          ctx.beginPath();
          ctx.arc(data[i], data[i + 1], width / 2, 0, 2 * Math.PI);
          ctx.fill();
        }
      }
    },
    line(data: Float32Array, count: number, color: string, top: number, height: number) {
      if (count < 2) return;
      if (gl) {
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(0, canvas.height - Math.round((top + height) * dpr), canvas.width, Math.round(height * dpr));
        gl.uniform1f(diameter, 0);
        gl.vertexAttrib3fv(1, rgb(color));
        gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW, 0, count * 2);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count - 1);
      } else if (ctx) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(0, top, canvas.width / dpr, height);
        ctx.clip();
        ctx.strokeStyle = color;
        ctx.lineWidth = 2;
        ctx.beginPath();
        for (let i = 0; i < count * 2; i += 2) ctx.lineTo(data[i], data[i + 1]);
        ctx.stroke();
        ctx.restore();
      }
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.removeEventListener("webglcontextrestored", init);
      gl?.deleteBuffer(buffer);
      gl?.deleteProgram(program);
    },
  };
}
